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
//! - the device tables: `tag_device`, `tag_resident`;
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
        DERIVED.with(|d| d.borrow_mut().push(id));
    }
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
fn unreached(mut todo: Vec<B>, arrays: &mut RegionArrays, derived: Vec<u64>) -> Option<Vec<u64>> {
    let mut dead: std::collections::HashSet<u64> = derived.into_iter().collect();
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
            && dead.remove(&derive::derived_id(b))
            && let Some(d) = derive::try_get_derived(derive::derived_id(b))
        {
            if d.sc.is_some() || d.bl.is_some() {
                return None;
            }
            todo.extend([d.f, d.g, d.h]);
        }
    }
    Some(dead.into_iter().collect())
}
