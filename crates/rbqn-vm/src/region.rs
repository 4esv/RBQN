//! Running the self-hosted compiler without keeping what it leaves behind (#174).
//!
//! One compile creates over a thousand arrays and as many derived objects. Reference
//! counts alone cannot free them: a closure stored in the scope it captured is a cycle.
//! But a compile is closed. It takes source text and returns plain data, and it stores
//! nothing outside its own scopes. So everything born during it is garbage afterwards,
//! except what can be reached from:
//! - the result (copied out below, so the program owns its constants exactly once);
//! - the scopes that existed before the call and that the compiler can write to;
//! - the error a `⎊` handler was looking at.
//!
//! `compile` records the births, marks from those roots and frees the rest.
//! System values (`•math`, ...) are resolved with recording paused, as they are cached.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rbqn_core::arrstore::{ArrRegion, RegionArrays};
use rbqn_core::{ArrData, BqnArr, IdMap, Val, get_arr, tag_arr, tag_arr_owned, value::B};

use crate::derive::{Derived, try_get_derived};
use crate::scope::Scope;

/// Derived objects and namespaces born in one open region.
#[derive(Default)]
struct Births {
    derived: IdMap<()>,
    ns: Vec<B>,
}

std::thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// Mirrors the array regions of `arrstore`: innermost last, `None` is a pause.
    static STACK: RefCell<Vec<Option<Births>>> = const { RefCell::new(Vec::new()) };
    /// The scopes reachable from the compiler last used (see `Persistent`).
    static PERSISTENT: RefCell<Option<Persistent>> = const { RefCell::new(None) };
}

/// Every scope a compiler can reach before a call. Older objects are immutable, so a new
/// one can only be referenced from them through a variable of one of these.
struct Persistent {
    roots: Vec<u64>,
    scopes: Vec<Rc<Scope>>,
}

fn with_top(f: impl FnOnce(&mut Births)) {
    if OPEN.get() {
        STACK.with(|s| {
            if let Some(Some(b)) = s.borrow_mut().last_mut() {
                f(b);
            }
        });
    }
}

pub(crate) fn derived_born(id: u64) {
    with_top(|b| {
        b.derived.insert(id, ());
    });
}

pub(crate) fn ns_born(ns: B) {
    with_top(|b| b.ns.push(ns));
}

/// True when functions or modifiers among `parts` were born in an open region, so a value
/// made of them cannot outlive it.
pub(crate) fn any_born(parts: [B; 3]) -> bool {
    OPEN.get()
        && STACK.with(|s| {
            s.borrow().iter().flatten().any(|r| {
                parts.iter().any(|&b| (b.is_fun() || b.is_md()) && r.derived.contains_key(&derived_id(b)))
            })
        })
}

/// True when recording is paused and derived object `id` was born in an open region: it
/// may be freed soon, so a value that outlives the region must not name it.
pub(crate) fn is_short_lived(id: u64) -> bool {
    OPEN.get()
        && STACK.with(|s| {
            let s = s.borrow();
            matches!(s.last(), Some(None)) && s.iter().flatten().any(|b| b.derived.contains_key(&id))
        })
}

fn derived_id(b: B) -> u64 {
    (b.0 & 0xFFFF_FFFF_FFFF) >> 3
}

/// Pops its `STACK` entry on drop, also when the compiler throws.
struct Entry(Option<ArrRegion>);

impl Entry {
    fn push(births: Option<Births>, arrays: ArrRegion) -> Entry {
        OPEN.set(true);
        STACK.with(|s| s.borrow_mut().push(births));
        Entry(Some(arrays))
    }

    /// Stop recording and return the births.
    fn finish(mut self) -> (Births, RegionArrays) {
        let births = STACK.with(|s| s.borrow_mut().last_mut().and_then(Option::take)).unwrap_or_default();
        let arrays = self.0.take().expect("a region finishes once").finish();
        (births, arrays) // `self` drops here and pops the (now empty) entry
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let open = STACK.with(|s| {
            let mut s = s.borrow_mut();
            s.pop();
            !s.is_empty()
        });
        OPEN.set(open);
    }
}

/// Run `f` with recording paused: what it creates is kept, as outside any region. For
/// code that caches values in statics.
pub fn unrecorded<T>(f: impl FnOnce() -> T) -> T {
    if !OPEN.get() {
        return f();
    }
    let _pause = Entry::push(None, ArrRegion::pause());
    f()
}

/// Everything born during a finished region, minus what `mark` moved out.
struct Dead {
    arrays: RegionArrays,
    derived: IdMap<()>,
}

impl Dead {
    fn contains(&self, b: B) -> bool {
        self.arrays.contains(b) || ((b.is_fun() || b.is_md()) && self.derived.contains_key(&derived_id(b)))
    }

    /// Keep everything born here that `todo` reaches. True when there was any.
    fn mark(&mut self, mut todo: Vec<B>, seen: &mut Seen) -> bool {
        let mut any = false;
        while let Some(b) = todo.pop() {
            if b.is_arr() {
                if let Some(d) = rbqn_core::peek_device(b) {
                    todo.extend(d.fill());
                } else if self.arrays.keep(b) {
                    any = true;
                    push_elements(b, &mut todo);
                }
            } else if b.is_fun() || b.is_md() {
                if self.derived.remove(&derived_id(b)).is_some() {
                    any = true;
                    if let Some(d) = try_get_derived(derived_id(b)) {
                        push_derived(&d, &mut todo, seen);
                    }
                }
            } else if b.is_nsp() {
                push_scope(&crate::namespace::get_ns(b).sc, &mut todo, seen);
            }
        }
        any
    }
}

/// Scopes visited by one mark, by address (each is kept alive by what names it).
#[derive(Default)]
struct Seen {
    scopes: IdMap<()>,
    /// Every scope visited, when a caller wants them.
    collect: Option<Vec<Rc<Scope>>>,
}

fn push_elements(b: B, todo: &mut Vec<B>) {
    if let Some(a) = get_arr(b) {
        if let ArrData::Boxed(v) = &a.data {
            todo.extend(v.iter().filter(|e| !e.is_f64() && !e.is_c32()));
        }
        todo.extend(a.fill.filter(|f| f.is_arr()));
    }
}

fn push_derived(d: &Derived, todo: &mut Vec<B>, seen: &mut Seen) {
    todo.extend([d.f, d.g, d.h]);
    if let Some(sc) = &d.sc {
        push_scope(sc, todo, seen);
    }
}

/// Everything a scope and its parents hold, `owned` included (its counts are released
/// through those handles when the scope ends).
fn push_scope(sc: &Rc<Scope>, todo: &mut Vec<B>, seen: &mut Seen) {
    let mut next = Some(sc);
    while let Some(sc) = next {
        if seen.scopes.insert(Rc::as_ptr(sc) as usize as u64, ()).is_some() {
            return;
        }
        push_vars(sc, todo);
        if let Some(c) = &mut seen.collect {
            c.push(sc.clone());
        }
        next = sc.psc.as_ref();
    }
}

fn push_vars(sc: &Scope, todo: &mut Vec<B>) {
    let object = |b: &&B| !b.is_f64() && !b.is_c32();
    todo.extend(sc.vars.borrow().iter().filter(object));
    todo.extend(sc.owned.borrow().iter());
    if let Some(ext) = &sc.ext {
        todo.extend(ext.vars.borrow().iter().filter(object));
    }
}

impl Persistent {
    /// Walk the whole graph of `roots`, constants of the code included.
    fn find(roots: Vec<B>) -> Persistent {
        let mut seen = Seen { collect: Some(Vec::new()), ..Seen::default() };
        let (mut objects, mut comps) = (IdMap::<()>::default(), IdMap::<()>::default());
        let bits = roots.iter().map(|b| b.0).collect();
        let mut todo = roots;
        while let Some(b) = todo.pop() {
            if b.is_nsp() {
                push_scope(&crate::namespace::get_ns(b).sc, &mut todo, &mut seen);
            } else if (b.is_arr() || b.is_fun() || b.is_md()) && objects.insert(b.0, ()).is_none() {
                if b.is_arr() {
                    if !rbqn_core::is_device_tagged(b) {
                        push_elements(b, &mut todo);
                    }
                } else if let Some(d) = try_get_derived(derived_id(b)) {
                    push_derived(&d, &mut todo, &mut seen);
                    if let Some(bl) = &d.bl
                        && comps.insert(std::sync::Arc::as_ptr(&bl.comp) as usize as u64, ()).is_none()
                    {
                        todo.extend(bl.comp.objs.iter().map(Val::b));
                    }
                }
            }
        }
        Persistent { roots: bits, scopes: seen.collect.unwrap_or_default() }
    }
}

/// Find the scopes `compiler` and the runtime functions called natively (inverses, `⌾`,
/// `⚇`) can write to, unless they are known from the last call.
fn find_persistent(compiler: B) {
    let mut roots = vec![compiler];
    roots.extend(crate::derive::native_callbacks());
    let known = PERSISTENT.with(|p| p.borrow().as_ref().is_some_and(|p| p.roots.iter().eq(roots.iter().map(|b| &b.0))));
    if !known {
        let found = Persistent::find(roots);
        PERSISTENT.with(|p| *p.borrow_mut() = Some(found));
    }
}

/// Free what a finished region left, keeping what the persistent scopes and `roots` reach.
fn sweep(mut dead: Dead, ns: Vec<B>, roots: Vec<B>) {
    let mut seen = Seen::default();
    let mut todo = Vec::new();
    PERSISTENT.with(|p| {
        for sc in p.borrow().iter().flat_map(|p| &p.scopes) {
            seen.scopes.insert(Rc::as_ptr(sc) as usize as u64, ());
            push_vars(sc, &mut todo);
        }
    });
    if dead.mark(todo, &mut seen) {
        // The compiler kept something new: its graph grew.
        PERSISTENT.with(|p| *p.borrow_mut() = None);
    }
    let mut todo = roots;
    todo.extend(ns);
    todo.extend(crate::modifiers::get_current_error());
    dead.mark(todo, &mut seen);
    crate::modifiers::forget_assembled();
    // NOTE: dropping these scopes releases no array: `Scope::owned` holds plain handles.
    crate::derive::free_derived(dead.derived.keys().copied());
    // SAFETY: the module comment lists every place that can still name a birth; all of them
    // were marked, and the arrays an outside `Arc` holds are announced to `arrstore`.
    unsafe { dead.arrays.free() };
}

/// A value of the result as the program's own: arrays born in the region are copied, so
/// each has exactly the counts its new owner holds. Anything else is shared, and goes to
/// `roots` in case it was born in the region.
fn copy_out(b: B, dead: &Dead, roots: &mut Vec<B>) -> Val {
    if !dead.arrays.contains(b) || rbqn_core::is_arr_merge(b) {
        if dead.contains(b) || rbqn_core::is_device_tagged(b) {
            roots.push(b);
        }
        // SAFETY: `b` is part of the live result of the call that just returned.
        return unsafe { rbqn_core::arrstore::share(b) };
    }
    let Some(a) = get_arr(b) else { return Val::plain(B::SENTINEL) };
    let data = match &a.data {
        ArrData::Boxed(v) => ArrData::Boxed(v.iter().map(|&e| copy_out(e, dead, roots).leak()).collect()),
        d => d.clone(),
    };
    // An array fill is a prototype nobody asks a compile result for.
    let fill = a.fill.filter(|f| !f.is_arr());
    let mut copy = BqnArr { shape: a.shape.clone(), data, fill, owns: false };
    copy.seal_counted(); // `leak` above moved one count per element in
    tag_arr_owned(copy)
}

/// Call `compiler` on `src`: `compiler⟨runtime, System, names, depths⟩ src`. Returns
/// `⟨bc, objs, blocks, bodies, indices, tokenInfo⟩` as a value the caller owns; everything
/// else the call created is freed. `names` are the variables already in scope (REPL),
/// all at `depth`.
pub(crate) fn compile(compiler: B, runtime: &[B], names: &[String], depth: f64, src: &[char]) -> Val {
    let text = |s: &mut dyn Iterator<Item = char>| tag_arr(BqnArr::new_vec_c32(s.map(|c| c as u32).collect()));
    find_persistent(compiler);

    let entry = Entry::push(Some(Births::default()), ArrRegion::open());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let names_b = if names.is_empty() {
            tag_arr(BqnArr::empty_harr())
        } else {
            tag_arr(BqnArr::from_b_vec(names.iter().map(|n| text(&mut n.chars())).collect()))
        };
        let args = tag_arr(BqnArr::from_b_vec(vec![
            tag_arr(BqnArr::from_b_vec(runtime.to_vec())),
            crate::derive::m_sys_fn(100),
            names_b,
            tag_arr(BqnArr::new_vec_f64(vec![depth; names.len()])),
        ]));
        crate::derive::c2(compiler, args, text(&mut src.iter().copied()))
    }));
    let (births, arrays) = entry.finish();
    let dead = Dead { arrays, derived: births.derived };
    let mut roots = Vec::new();
    // The call may have built runtime1, whose inverse functions have scopes too.
    find_persistent(compiler);
    let result = result.map(|r| copy_out(r, &dead, &mut roots));
    sweep(dead, births.ns, roots);
    result.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}
