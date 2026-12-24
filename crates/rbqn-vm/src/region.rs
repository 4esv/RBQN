//! Region reclamation for the self-hosted compiler (#161, #174).
//!
//! One compile leaves over a thousand arrays and hundreds of derived objects behind. Counts
//! cannot free them: a closure holds its scope and the scope's slots hold the closure. But
//! a compile is a closed call: what it makes can reach the outside only through its result
//! or through a store into something older. So a region logs what the call makes, and at
//! the end frees all of it except what the result reaches. A store into something older
//! makes `finish` free nothing (`arrstore::region_escape`). Those stores are:
//! - variables of a scope made before the region: `Scope::barrier`, on every write;
//! - namespaces, and so the cached `•math` and the like: `store_ns`;
//! - the device tables, `tag_device` and `tag_resident`, and the upload caches;
//! - runtime1, built on first use: `ensure_rt1`;
//! - FFI objects, and system functions other than the pure ones: `sys_fn_is_pure`.
//!
//! Arrays are immutable, so an older array cannot come to hold a new one, and the
//! hash-cons table of `m_structural` is weak (an entry whose object is gone is a miss).
use rbqn_core::B;
use rbqn_core::arrstore::{self, RegionArrays};

use crate::block::Block;
use crate::derive;

std::thread_local! {
    /// Ids of the derived objects made in the open region.
    static DERIVED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Record a new derived object (called by `store_derived`).
#[inline]
pub(crate) fn derived_born(id: u64) {
    if arrstore::region_active() {
        push(id);
    }
}

#[cold]
#[inline(never)]
fn push(id: u64) {
    DERIVED.with(|d| d.borrow_mut().push(id));
}

/// Closes the region without freeing when the call unwinds.
struct Open;

impl Drop for Open {
    fn drop(&mut self) {
        crate::scope::set_region_open(false);
        arrstore::region_escape();
        arrstore::region_end();
        DERIVED.with(|d| d.borrow_mut().clear());
    }
}

/// Run `f` in a region and free everything it made that its result does not reach.
/// `f` returns the compiled block (whose `Comp` holds every handle the program keeps) and
/// any plain data the caller wants. If `f` fails or a value escaped, nothing is freed.
///
/// # Safety
/// `T` must hold no value handle, and `f` must not put one in anything it borrows: only the
/// block's handles are kept alive.
pub(crate) unsafe fn run<T, E>(
    f: impl FnOnce() -> Result<(std::sync::Arc<Block>, T), E>,
) -> Result<(std::sync::Arc<Block>, T), E> {
    if !arrstore::region_begin() {
        return f();
    }
    crate::scope::set_region_open(true);
    let open = Open;
    let r = f();
    if let Ok((block, _)) = &r {
        std::mem::forget(open);
        crate::scope::set_region_open(false);
        let derived = DERIVED.with(|d| std::mem::take(&mut *d.borrow_mut()));
        let comp = &block.comp;
        let mut roots = vec![comp.src, comp.fullpath, comp.indices, comp.name_list];
        roots.extend_from_slice(&comp.objs);
        if let Some(mut arrays) = arrstore::region_end()
            && let Some(dead) = unreached(roots, &mut arrays, derived)
        {
            crate::modifiers::forget_assembled();
            derive::free_derived(&dead);
            // SAFETY: `unreached` took everything the block's handles reach out of `arrays`.
            // The region saw no store into anything older, so the rest was reachable only
            // from the call's own frames, scopes and derived objects, which are gone, and
            // every `Arc` that `f` read an array through died with its locals.
            unsafe { arrays.free() };
        }
    }
    r
}

/// Walk from `roots`, take every array reached out of `arrays`, and return the derived
/// objects of the region that were not reached. `None` when a closure is reached: its
/// scope may hold anything, so the whole region stays.
fn unreached(mut todo: Vec<B>, arrays: &mut RegionArrays, mut derived: Vec<u64>) -> Option<Vec<u64>> {
    let mut dead: rbqn_core::IdMap<()> = derived.iter().map(|&id| (id, ())).collect();
    while let Some(b) = todo.pop() {
        if b.is_arr() {
            if arrays.keep(b)
                && let Some(a) = rbqn_core::get_arr(b)
            {
                todo.extend(a.fill);
                if let rbqn_core::ArrData::Boxed(v) = &a.data {
                    todo.extend_from_slice(v);
                }
            }
        } else if (b.is_fun() || b.is_md())
            && dead.remove(&derive::derived_id(b)).is_some()
            && let Some(d) = derive::try_get_derived(derive::derived_id(b))
        {
            if d.sc.is_some() || d.bl.is_some() {
                return None;
            }
            todo.extend([d.f, d.g, d.h]);
        }
    }
    // Trains and modifier applications built only from functions that stay are kept too:
    // they hold no data, the compiler's code has finitely many of them, and the hash-cons
    // table hands them to the next compile. Parts are born first, so one pass finds all.
    derived.retain(|id| {
        if derive::is_shared_operation(*id, |part| !dead.contains_key(&part)) {
            dead.remove(id);
        }
        dead.contains_key(id)
    });
    Some(derived)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{Body, Comp, CompKind};
    use crate::scope::Scope;
    use rbqn_core::array::BqnArr;
    use std::rc::Rc;
    use std::sync::Arc;

    fn block(objs: Vec<B>) -> Arc<Block> {
        let n = B::SENTINEL;
        let comp = Comp { src: n, fullpath: n, indices: n, name_list: n, objs, kind: CompKind::Unknown, block_am: 0 };
        Arc::new(Block {
            comp: Arc::new(comp), ty: 0, imm: false, bc: vec![], map: vec![], blocks: vec![], body_count: 0,
            bodies: vec![], dy_body: None, inv_m_body: None, inv_x_body: None, inv_w_body: None,
        })
    }

    fn scope() -> Rc<Scope> {
        Rc::new(Scope::new(Arc::new(Body::new(2, 0, 4, 2)), None, 2, &[]))
    }

    fn list(n: usize) -> B {
        rbqn_core::tag_arr(BqnArr::new_vec_f64(vec![0.5; n]))
    }

    /// Runs one region: a closure and an array in the scope the closure holds (a cycle), a
    /// result holding a nested array, and, if given, a store into `old`. Returns the block,
    /// the closure's id and the state of its scope afterwards (dropped or not).
    fn compile(old: Option<&Rc<Scope>>) -> (Arc<Block>, u64, bool) {
        let mut seen = None;
        // SAFETY: test only: the closure's id and a weak reference to its scope escape.
        let (b, id) = unsafe {
            run(|| {
                let sc = scope();
                let f = derive::m_fun_block(block(vec![]), sc.clone());
                sc.var_set(0, f);
                sc.var_set(1, list(3));
                if let Some(old) = old {
                    old.var_set(0, sc.var_get(1));
                }
                seen = Some(Rc::downgrade(&sc));
                let kept = rbqn_core::tag_arr(BqnArr::from_b_vec(vec![list(4), derive::m_atop(B::SENTINEL, B::m_f64(1.0))]));
                Ok::<_, ()>((block(vec![kept]), derive::derived_id(f)))
            })
        }
        .unwrap();
        (b, id, seen.unwrap().strong_count() == 0)
    }

    #[test]
    fn frees_cycles_keeps_the_result_and_yields_to_an_escape() {
        let (b, id, freed) = compile(None);
        assert!(freed && derive::try_get_derived(id).is_none(), "the closure and its scope are gone");
        let kept = rbqn_core::get_arr(b.comp.objs[0]).unwrap();
        assert_eq!(rbqn_core::get_arr(kept.get(0).unwrap()).unwrap().ia(), 4);
        assert!(derive::try_get_derived(derive::derived_id(kept.get(1).unwrap())).is_some());

        // A store into a scope older than the region: nothing is freed.
        let old = scope();
        let (_, id, freed) = compile(Some(&old));
        assert!(!freed && derive::try_get_derived(id).is_some());
        assert_eq!(rbqn_core::get_arr(old.var_get(0)).unwrap().ia(), 3);
    }
}
