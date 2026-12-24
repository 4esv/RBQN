use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use crate::array::{ArrData, BqnArr};
use crate::value::{B, ARR_TAG, tagu64};

/// Fast hasher for u64/u128 keys: a splitmix64 finalizer instead of SipHash.
/// Mixes every input bit into both the low (bucket) and high (control byte) bits,
/// so it works for sequential ids and for f64 bit patterns alike.
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl std::hash::Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = mix64(self.0 ^ n);
    }
    fn write_u128(&mut self, n: u128) {
        self.0 = mix64(mix64(self.0 ^ n as u64) ^ (n >> 64) as u64);
    }
}

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub type IdMap<V> = HashMap<u64, V, std::hash::BuildHasherDefault<IdHasher>>;

/// Ids for device-tagged values only (PENDING / RESIDENT / DEVICE_HOST keys).
/// Host arrays carry an `Arc` pointer instead of an id.
static ARR_COUNTER: AtomicU64 = AtomicU64::new(1);

// Handle layout (payload of ARR_TAG, 48 bits):
//   host array:   `Arc::into_raw(..)` address, 8-byte aligned; bit 0 = merge flag, bit 1 = 0.
//   device value: `(id << 3) | 2`; id keys the thread-local tables below.
// A host handle is valid on every thread: `get_arr` needs no table.
// NOTE: the strong count taken by `tag_arr` is released only by dropping a `Val` that
// owns it (#145, stage 1). Every existing caller holds a plain `B` and so never frees
// (#124): an address is never reused while a `B` can name it, unless its owner dropped
// a `Val` after proving the array unreachable.
//
// NOTE: The device tables are thread-local: device values (PENDING, RESIDENT and
// their host-side cache DEVICE_HOST) do not cross threads yet; GPU and FFI calls
// run synchronously on the interpreter thread. Every borrow is a single insert or
// get+Arc clone that runs no user code and cannot panic, so catch_unwind (⎊) can
// never observe a live borrow.
std::thread_local! {
    static DEVICE_HOST: std::cell::RefCell<IdMap<Arc<BqnArr>>> = std::cell::RefCell::new(IdMap::default());
}

const PTR_MASK: u64 = 0xFFFF_FFFF_FFF8;

// A host handle stores the allocation address, so the array must be Send + Sync
// for a `B` to be readable on any thread.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<BqnArr>();
};

/// Element count from which a freshly tagged array means "this program does
/// array work": the first such array fires the hook registered with
/// `register_large_arr_hook` (once per process). The GPU runtime uses it to
/// start device creation only in programs that may need a device.
pub const LARGE_ARR_HINT: usize = 1 << 16;
static LARGE_ARR_HOOK: OnceLock<fn()> = OnceLock::new();
static LARGE_ARR_FIRED: AtomicBool = AtomicBool::new(false);

pub fn register_large_arr_hook(f: fn()) {
    let _ = LARGE_ARR_HOOK.set(f);
}

#[inline]
fn large_arr_hint(ia: usize) {
    if ia >= LARGE_ARR_HINT
        && let Some(f) = LARGE_ARR_HOOK.get()
        && !LARGE_ARR_FIRED.swap(true, Ordering::Relaxed)
    {
        f();
    }
}

/// Host arrays currently allocated through `tag_*` (created minus freed by `Val`).
static LIVE_ARRAYS: AtomicUsize = AtomicUsize::new(0);

/// Number of host arrays tagged and not yet freed. Arrays held as plain `B` are
/// never freed, so this only goes down when a `Val` drops the last strong count.
pub fn live_arrays() -> usize {
    LIVE_ARRAYS.load(Ordering::Relaxed)
}

/// Debug quarantine (#160): when on, dropping the last `Val` of a host array does
/// not free it. The allocation is parked in `GRAVE` and its address is added to
/// `DEAD`; `get_arr` on a dead handle panics. A bad free then fails
/// deterministically instead of reading freed (or reused) memory. On under
/// `debug_assertions` or `RBQN_QUARANTINE=1`.
static QUARANTINE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    cfg!(debug_assertions) || std::env::var("RBQN_QUARANTINE").is_ok_and(|v| v == "1")
});
static DEAD: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<usize>>> =
    std::sync::LazyLock::new(Default::default);
static GRAVE: std::sync::LazyLock<std::sync::Mutex<Vec<Arc<BqnArr>>>> =
    std::sync::LazyLock::new(Default::default);

/// True when the quarantine is active.
pub fn quarantine_enabled() -> bool {
    *QUARANTINE
}

/// Freed-address queue (#163). Caches keyed by handle bits (the GPU upload
/// caches) must forget an address when its array is freed, or a reused address
/// would hit a stale entry. When tracking is on, `Val::drop` queues the address
/// of an array it is about to free; the cache owner drains it with `take_freed`
/// before every lookup. Global, so a free on any thread is seen.
static TRACK_FREES: AtomicBool = AtomicBool::new(false);
static FREED_PENDING: AtomicBool = AtomicBool::new(false);
static FREED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// Start queueing freed addresses (see `FREED`).
pub fn track_frees() {
    TRACK_FREES.store(true, Ordering::Relaxed);
}

/// Addresses freed since the last call (empty fast path: one atomic load).
#[inline]
pub fn take_freed() -> Vec<u64> {
    if !FREED_PENDING.load(Ordering::Acquire) {
        return Vec::new();
    }
    let mut q = FREED.lock().unwrap_or_else(|e| e.into_inner());
    FREED_PENDING.store(false, Ordering::Release);
    std::mem::take(&mut *q)
}

/// True when cache key `key` (host handle bits, flags allowed) names a freed address.
#[inline]
pub fn key_freed(key: u64, freed: &[u64]) -> bool {
    key & 2 == 0 && freed.contains(&(key & PTR_MASK))
}

fn queue_freed(addr: usize) {
    let mut q = FREED.lock().unwrap_or_else(|e| e.into_inner());
    q.push(addr as u64);
    FREED_PENDING.store(true, Ordering::Release);
}

#[cold]
#[inline(never)]
fn use_after_free(addr: usize) -> ! {
    eprintln!("use after free of array handle {addr:#x}");
    panic!("use after free of array handle {addr:#x}");
}

std::thread_local! {
    static BIRTHS: std::cell::RefCell<Option<Vec<u64>>> = const { std::cell::RefCell::new(None) };
    static BIRTH_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Nest-safe freshness probe: start recording (if not already) and return a mark.
/// Pair with `births_release`. Unlike `births_begin` it does not discard an
/// enclosing recording.
pub fn births_mark() -> usize {
    BIRTH_DEPTH.with(|d| d.set(d.get() + 1));
    BIRTHS.with(|b| b.borrow_mut().get_or_insert_with(Vec::new).len())
}

/// True when host handle `b` was created after `mark` on this thread.
pub fn born_since(mark: usize, b: B) -> bool {
    BIRTHS.with(|v| {
        v.borrow().as_ref().is_some_and(|v| v.get(mark..).is_some_and(|s| s.iter().rev().any(|&x| x == b.0)))
    })
}

/// End the span opened by `births_mark`; the last release stops recording.
pub fn births_release() {
    let d = BIRTH_DEPTH.with(|d| {
        d.set(d.get() - 1);
        d.get()
    });
    if d == 0 {
        BIRTHS.with(|b| *b.borrow_mut() = None);
    }
}

// Region reclamation (#161, #174): one call whose every allocation is logged can give all
// of it back at once, cycles included, when nothing it made got out except through values
// the caller names. The self-hosted compiler is that call: its closures capture the scopes
// that hold them, so no count of its arrays ever reaches zero. This module logs births and
// deaths and frees; `rbqn_vm::region` decides what is reachable and raises `region_escape`
// wherever a value can enter storage older than the region.
std::thread_local! {
    static REGION_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REGION_ESCAPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Array addresses in event order: a birth is the address, a death the address | 1.
    static REGION_LOG: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[inline(always)]
fn region_log(event: usize) {
    if REGION_ON.with(|r| r.get()) {
        region_push(event);
    }
}

/// Out of line: `region_log` is inlined wherever an array is dropped.
#[cold]
#[inline(never)]
fn region_push(event: usize) {
    REGION_LOG.with(|l| l.borrow_mut().push(event));
}

/// The array at `a` is being dropped (called by `BqnArr::drop`).
#[inline(always)]
pub(crate) fn region_death(a: *const BqnArr) {
    region_log(a.addr() | 1);
}

/// Start logging this thread's arrays. False (and no change) inside another region:
/// everything then belongs to the outer one.
pub fn region_begin() -> bool {
    if REGION_ON.with(|r| r.replace(true)) {
        return false;
    }
    REGION_ESCAPED.with(|e| e.set(false));
    REGION_LOG.with(|l| l.borrow_mut().clear());
    true
}

/// True while a region is open on this thread.
#[inline(always)]
pub fn region_active() -> bool {
    REGION_ON.with(|r| r.get())
}

/// A value may have been stored somewhere that outlives the open region, so nothing the
/// region made is freed. No-op when no region is open.
#[cold]
pub fn region_escape() {
    REGION_ESCAPED.with(|e| e.set(true));
}

/// Close the region. `Some(live)`: the addresses of the arrays it made that are still
/// allocated. `None`: a value escaped (`region_escape`), nothing may be freed.
pub fn region_end() -> Option<RegionArrays> {
    REGION_ON.with(|r| r.set(false));
    let log = REGION_LOG.with(|l| std::mem::take(&mut *l.borrow_mut()));
    if REGION_ESCAPED.with(|e| e.replace(false)) {
        return None;
    }
    // Replay in order: an address freed and handed out again is live by its last event.
    let mut live = RegionArrays::default();
    live.0.reserve(log.len() / 2);
    for e in log {
        if e & 1 == 0 {
            live.0.insert(e as u64);
        } else {
            live.0.remove(&(e as u64 & !1));
        }
    }
    Some(live)
}

/// The arrays a closed region left behind (see `region_end`).
#[derive(Default)]
pub struct RegionArrays(std::collections::HashSet<u64, std::hash::BuildHasherDefault<IdHasher>>);

impl RegionArrays {
    /// Take `b` out of the set: it stays alive. True when it was in it.
    pub fn keep(&mut self, b: B) -> bool {
        is_host_arr(b) && self.0.remove(&(b.0 & PTR_MASK))
    }

    /// Free every array still in the set, whatever its count: the counts left are ones that
    /// were leaked (`Slot::leak`, `pin`) into places that no longer exist. Counts those
    /// arrays hold on arrays outside the set stay leaked.
    ///
    /// # Safety
    /// No handle and no `Arc` of an array in the set may be used afterwards.
    pub unsafe fn free(self) {
        for addr in self.0 {
            let ptr = std::ptr::with_exposed_provenance::<BqnArr>(addr as usize);
            // SAFETY: the log says the array is allocated: it saw the birth (`tag_host`, so the
            // address is an `Arc::into_raw` one) and `BqnArr::drop` reports every death. The
            // caller gives up all counts, so releasing all but one, then adopting the last, is
            // ours to do. `Arc` is ManuallyDrop: the `Val` below holds that last count.
            let mut arc = unsafe {
                let arc = std::mem::ManuallyDrop::new(Arc::from_raw(ptr));
                for _ in 1..Arc::strong_count(&arc) {
                    Arc::decrement_strong_count(ptr);
                }
                arc
            };
            // Elements in the set are freed by this loop, others keep the count: no release.
            if let Some(a) = Arc::get_mut(&mut arc) {
                a.owns = false;
            }
            drop(Val(tagu64(addr, ARR_TAG)));
        }
    }
}

/// True for a host array handle (not device-tagged).
#[inline]
pub fn is_host_handle(b: B) -> bool {
    is_host_arr(b)
}

/// True when `a` and `b` are host handles of the same allocation.
#[inline]
pub fn same_array(a: B, b: B) -> bool {
    is_host_arr(a) && is_host_arr(b) && (a.0 ^ b.0) & PTR_MASK == 0
}

/// Start recording the handles `tag_*` creates on this thread (replaces any
/// earlier recording). Used to prove an array is fresh: made after this call.
pub fn births_begin() {
    BIRTHS.with(|b| *b.borrow_mut() = Some(Vec::new()));
}

/// Stop recording and return the host handles (as `B` bits, flags included)
/// created since `births_begin`.
pub fn births_end() -> Vec<u64> {
    BIRTHS.with(|b| b.borrow_mut().take()).unwrap_or_default()
}

#[inline]
fn tag_host(arr: BqnArr, flags: u64) -> B {
    large_arr_hint(arr.ia());
    let addr = Arc::into_raw(Arc::new(arr)).expose_provenance() as u64;
    LIVE_ARRAYS.fetch_add(1, Ordering::Relaxed);
    assert!(
        addr & !PTR_MASK == 0,
        "array allocation {addr:#x} is not 8-byte aligned or does not fit in 48 bits"
    );
    region_log(addr as usize);
    let b = tagu64(addr | flags, ARR_TAG);
    BIRTHS.with(|v| {
        if let Some(v) = v.borrow_mut().as_mut() {
            v.push(b.0);
        }
    });
    b
}

pub fn tag_arr(arr: BqnArr) -> B {
    tag_host(arr, 0)
}

/// Like `tag_arr`, but the caller owns the array's strong count.
pub fn tag_arr_owned(arr: BqnArr) -> Val {
    Val(tag_host(arr, 0))
}

/// An owned value. For a host array it owns one strong count: `Clone` adds one,
/// `Drop` releases one and frees the array when it was the last. Numbers, chars,
/// functions and device-tagged values carry no count here (Clone/Drop do nothing).
///
/// Not `Copy`, so a double drop does not type-check. `b()` is a `Copy` view that
/// must not outlive the `Val`; `leak()` gives up ownership (what every caller
/// holding a plain `B` does implicitly today).
pub struct Val(B);

#[inline]
fn is_host_arr(b: B) -> bool {
    b.is_arr() && b.0 & 2 == 0
}

#[inline]
fn host_ptr(b: B) -> *const BqnArr {
    std::ptr::with_exposed_provenance::<BqnArr>((b.0 & PTR_MASK) as usize)
}

impl Val {
    /// Wrap a non-array value (number, char, function). Arrays need
    /// `tag_arr_owned` or `from_b_owned`; this panics on one to keep ownership explicit.
    pub fn plain(b: B) -> Val {
        assert!(!b.is_arr(), "Val::plain on an array handle");
        Val(b)
    }

    /// Adopt the strong count of a handle that was leaked (created by `tag_arr`
    /// and held as a plain `B`).
    ///
    /// # Safety
    /// The caller must own that count: no other `Val` may adopt the same count,
    /// and no copy of `b` may be read after the returned `Val` is dropped (unless
    /// another count keeps the array alive). Device-tagged handles are fine (no-op).
    pub unsafe fn from_b_owned(b: B) -> Val {
        Val(b)
    }

    /// Copy view for read-only use that does not outlive this `Val`.
    #[inline]
    pub fn b(&self) -> B {
        self.0
    }

    /// Give up ownership without releasing the count: the array stays alive.
    pub fn leak(self) -> B {
        let b = self.0;
        std::mem::forget(self);
        b
    }
}

/// Give a plain handle one extra strong count that nobody releases: the array
/// now outlives whatever `Val` owns it (#161). This is how a copy of a slot-owned
/// handle escapes into a long-lived location. No-op for anything but a host array.
#[inline]
pub fn pin(b: B) {
    if is_host_arr(b) {
        // SAFETY: `b` names a live allocation (a `B` is only read while its owner
        // lives, which is the contract of every caller); the added count is never released.
        unsafe { Arc::increment_strong_count(host_ptr(b)) };
    }
}

/// A new `Val` sharing `b`'s allocation: one more strong count, released when it drops.
///
/// # Safety
/// `b` must name a live allocation (some count of it is held for the duration).
#[inline]
pub unsafe fn share(b: B) -> Val {
    if is_host_arr(b) {
        // SAFETY: the caller guarantees a live allocation behind `b`.
        unsafe { Arc::increment_strong_count(host_ptr(b)) };
    }
    Val(b)
}

/// Make the fresh boxed array `r` own its elements when every host-array element of it
/// is an array `is_arg` accepts (an argument of the call that built it, so alive for
/// the call) and a host-array fill is one `fill_ok` accepts (made during that call,
/// referenced by nothing else, so it stays leaked): each such element gets a count of its own
/// (`pin`) and `r.owns` is set (#161). Returns false, changing nothing, when `r` is not
/// uniquely held, not boxed, already owning, or holds anything else (then the caller
/// must keep the arguments alive forever, as before).
pub fn adopt_args(r: B, is_arg: impl Fn(B) -> bool, fill_ok: impl Fn(B) -> bool) -> bool {
    if !is_host_arr(r) {
        return false;
    }
    // SAFETY: `r` is a live host handle; ManuallyDrop keeps this from touching the count.
    let mut arc = std::mem::ManuallyDrop::new(unsafe { Arc::from_raw(host_ptr(r)) });
    let Some(a) = Arc::get_mut(&mut arc) else { return false };
    if a.owns || a.fill.is_some_and(|f| is_host_arr(f) && !fill_ok(f)) {
        return false;
    }
    let ArrData::Boxed(v) = &a.data else { return false };
    if !v.iter().all(|&e| !is_host_arr(e) || is_arg(e)) {
        return false;
    }
    let mut any = false;
    for &e in v {
        if is_host_arr(e) {
            pin(e);
            any = true;
        }
    }
    a.owns = any;
    true
}

/// True for a host array handle (the kind `pin` and `Val` act on).
#[inline]
pub fn is_owned_kind(b: B) -> bool {
    is_host_arr(b)
}

impl Clone for Val {
    fn clone(&self) -> Val {
        if is_host_arr(self.0) {
            // SAFETY: `self` owns a strong count of the live allocation behind this
            // host handle (built by `tag_host` from `Arc::into_raw`), so the count
            // is at least 1 and the pointer is valid; the increment gives the clone
            // its own count.
            unsafe { Arc::increment_strong_count(host_ptr(self.0)) };
        }
        Val(self.0)
    }
}

impl Drop for Val {
    fn drop(&mut self) {
        if is_host_arr(self.0) {
            if *QUARANTINE {
                // SAFETY: as below; the adopted count is parked, not released.
                let arc = unsafe { Arc::from_raw(host_ptr(self.0)) };
                if Arc::strong_count(&arc) == 1 {
                    if TRACK_FREES.load(Ordering::Relaxed) {
                        queue_freed(host_ptr(self.0) as usize);
                    }
                    if !DEAD.lock().unwrap_or_else(|e| e.into_inner()).insert(host_ptr(self.0) as usize) {
                        eprintln!("double free of array handle {:#x}", host_ptr(self.0) as usize);
                        panic!("double free of array handle {:#x}", host_ptr(self.0) as usize);
                    }
                    LIVE_ARRAYS.fetch_sub(1, Ordering::Relaxed);
                    region_death(host_ptr(self.0));
                    // The parked array never runs `BqnArr::drop`: release its element counts now.
                    let mut arc = arc;
                    if let Some(a) = Arc::get_mut(&mut arc) {
                        a.release_owned();
                    }
                    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push(arc);
                }
                return;
            }
            // SAFETY: `self` owns one strong count (see `Clone`/`from_b_owned`) and
            // is being dropped, so adopting that count into an `Arc` is exactly
            // releasing it. `into_inner` returns the array only when this was the
            // last count (atomically), so the counter drops exactly when it frees.
            let arc = unsafe { Arc::from_raw(host_ptr(self.0)) };
            // NOTE: queue before the release, so no thread sees the address reused
            // before the queue names it. A failed `into_inner` only evicts early.
            if TRACK_FREES.load(Ordering::Relaxed) && Arc::strong_count(&arc) == 1 {
                queue_freed(host_ptr(self.0) as usize);
            }
            if let Some(arr) = Arc::into_inner(arc) {
                LIVE_ARRAYS.fetch_sub(1, Ordering::Relaxed);
                region_death(host_ptr(self.0)); // `arr` moved: its own drop reports a stack address
                drop(arr);
            }
        }
    }
}

std::thread_local! {
    static DRAINING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DEFERRED: std::cell::RefCell<Vec<B>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Release one strong count of each host-array handle in `v` (the elements of an
/// owning array being freed, #161). Iterative: a release that frees a nested owning
/// array defers its elements to a thread-local worklist instead of recursing, so
/// freeing a deeply nested value cannot overflow the native stack.
pub(crate) fn release_elems(v: &[B]) {
    // NOTE: try_with: during thread teardown the cells may be gone; then leak.
    match DRAINING.try_with(|d| d.replace(true)) {
        Err(_) => return,
        Ok(true) => {
            let _ = DEFERRED.try_with(|q| q.borrow_mut().extend(v.iter().copied().filter(|&b| is_host_arr(b))));
            return;
        }
        Ok(false) => {}
    }
    for &b in v {
        // SAFETY: the owning array held one count of each host-array element.
        drop(unsafe { Val::from_b_owned(b) });
    }
    while let Ok(Some(b)) = DEFERRED.try_with(|q| q.borrow_mut().pop()) {
        // SAFETY: as above; deferred by a nested owning array's release.
        drop(unsafe { Val::from_b_owned(b) });
    }
    let _ = DRAINING.try_with(|d| d.set(false));
}

/// Tag an array as a merge target (ARMM opcode).
/// Uses bit 0 of the payload to distinguish from plain arrays (LSTM).
/// v_set checks this bit to destructure along the first axis (major cells).
pub fn tag_arr_merge(arr: BqnArr) -> B {
    tag_host(arr, 1)
}

/// Check if a B value is an array tagged as a merge target (ARMM).
pub fn is_arr_merge(b: B) -> bool {
    b.is_arr() && (b.0 & 0x7) == 1
}

/// Returns a shared handle; clone the inner BqnArr explicitly to mutate.
/// A device-tagged value still pending on the GPU is materialized here (one
/// readback), cached in DEVICE_HOST, and dropped from PENDING.
pub fn get_arr(b: B) -> Option<Arc<BqnArr>> {
    if !b.is_arr() {
        return None;
    }
    if b.0 & 2 == 0 {
        let ptr = host_ptr(b);
        if *QUARANTINE && DEAD.lock().unwrap_or_else(|e| e.into_inner()).contains(&(ptr as usize)) {
            use_after_free(ptr as usize);
        }
        // SAFETY: a host handle is built only by `tag_host` from `Arc::into_raw`. Its
        // strong count is released only when a `Val` owning it drops, and that owner
        // promises no `B` copy is read afterwards (`from_b_owned`), so the allocation
        // is live and `ptr` carries its (exposed) provenance. The increment gives the returned Arc its
        // own count, which `from_raw` then adopts.
        return Some(unsafe {
            Arc::increment_strong_count(ptr);
            Arc::from_raw(ptr)
        });
    }
    let id = (b.0 & 0xFFFFFFFFFFFF) >> 3;
    if let Some(a) = DEVICE_HOST.with(|s| s.borrow().get(&id).cloned()) {
        return Some(a);
    }
    if let Some(r) = peek_resident(b) {
        return Some(download_resident(id, &r));
    }
    // NOTE: materialize outside any borrow: it runs GPU code.
    let dv = PENDING.with(|p| p.borrow().get(&id).cloned())?;
    let arr = Arc::new(dv.materialize());
    DEVICE_HOST.with(|s| s.borrow_mut().insert(id, arr.clone()));
    PENDING.with(|p| p.borrow_mut().remove(&id));
    dv.materialized(b.0);
    Some(arr)
}

/// A lazily materialized array living off-host (GPU). Shape and fill are
/// host-side so shape queries never force a readback.
pub trait DeviceValue: std::any::Any {
    fn shape(&self) -> &[usize];
    fn fill(&self) -> Option<B>;
    /// Read back and build the host array (called at most once per value).
    fn materialize(&self) -> BqnArr;
    fn as_any(&self) -> &dyn std::any::Any;
    /// Called once after `materialize`, with the value's `B` bits.
    fn materialized(&self, _bits: u64) {}
}

std::thread_local! {
    static PENDING: std::cell::RefCell<IdMap<Arc<dyn DeviceValue>>> = std::cell::RefCell::new(IdMap::default());
}

/// Register a pending device value. Payload bit 1 marks it device-tagged.
pub fn tag_device(v: Arc<dyn DeviceValue>) -> B {
    region_escape(); // the device tables outlive any region
    let id = ARR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    PENDING.with(|p| p.borrow_mut().insert(id, v));
    tagu64((id << 3) | 2, ARR_TAG)
}

/// Bit test only: true if `b` was created by `tag_device` (pending or not).
#[inline]
pub fn is_device_tagged(b: B) -> bool {
    b.is_arr() && (b.0 & 2) != 0
}

/// The pending device value behind `b`, without materializing. None once materialized.
pub fn peek_device(b: B) -> Option<Arc<dyn DeviceValue>> {
    if !is_device_tagged(b) {
        return None;
    }
    let id = (b.0 & 0xFFFFFFFFFFFF) >> 3;
    PENDING.with(|p| p.borrow().get(&id).cloned())
}

// Device-resident arrays (•gpu.Tensor and •gpu results): a BqnArr holding
// ArrData::Gpu, tagged like a pending device value (payload bit 1). The entry
// stays after the first download, so GPU consumers keep using the buffer while
// host consumers read the copy cached in DEVICE_HOST.
std::thread_local! {
    static RESIDENT: std::cell::RefCell<IdMap<Arc<BqnArr>>> = std::cell::RefCell::new(IdMap::default());
}
static RESIDENT_DOWNLOAD_HOOK: OnceLock<fn(&BqnArr) -> BqnArr> = OnceLock::new();

/// Set by the GPU runtime: read a resident array back into host data.
pub fn register_resident_download(f: fn(&BqnArr) -> BqnArr) {
    let _ = RESIDENT_DOWNLOAD_HOOK.set(f);
}

/// Register a resident array (`arr.data` is `ArrData::Gpu`).
pub fn tag_resident(arr: BqnArr) -> B {
    region_escape(); // the device tables outlive any region
    debug_assert!(matches!(arr.data, crate::array::ArrData::Gpu(_)));
    let id = ARR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    RESIDENT.with(|r| r.borrow_mut().insert(id, Arc::new(arr)));
    tagu64((id << 3) | 2, ARR_TAG)
}

/// The resident array behind `b` (data still `ArrData::Gpu`), without downloading.
pub fn peek_resident(b: B) -> Option<Arc<BqnArr>> {
    if !is_device_tagged(b) {
        return None;
    }
    let id = (b.0 & 0xFFFFFFFFFFFF) >> 3;
    RESIDENT.with(|r| r.borrow().get(&id).cloned())
}

/// First host touch of a resident value: one download, cached under the same id.
fn download_resident(id: u64, r: &BqnArr) -> Arc<BqnArr> {
    let f = RESIDENT_DOWNLOAD_HOOK.get().expect("resident array without a GPU runtime");
    // NOTE: download outside any borrow: it runs GPU code.
    let arr = Arc::new(f(r));
    DEVICE_HOST.with(|s| s.borrow_mut().insert(id, arr.clone()));
    arr
}

/// Shape of an array value without forcing a pending device value.
pub fn arr_shape(b: B) -> Option<Vec<usize>> {
    if let Some(d) = peek_device(b) {
        return Some(d.shape().to_vec());
    }
    if let Some(r) = peek_resident(b) {
        return Some(r.shape.clone());
    }
    get_arr(b).map(|a| a.shape.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nums(n: usize) -> BqnArr {
        BqnArr::from_b_vec((0..n).map(B::m_usz).collect())
    }

    #[test]
    fn handle_is_aligned_pointer_and_flags_survive() {
        let a = tag_arr(nums(3));
        let m = tag_arr_merge(nums(2));
        assert!(a.is_arr() && m.is_arr());
        assert!(!is_arr_merge(a) && is_arr_merge(m));
        assert!(!is_device_tagged(a) && !is_device_tagged(m));
        assert_eq!(get_arr(m).unwrap().shape, vec![2]);
        assert_eq!(arr_shape(a), Some(vec![3]));
    }

    #[test]
    fn same_handle_same_allocation() {
        let a = tag_arr(nums(4));
        let x = get_arr(a).unwrap();
        let y = get_arr(a).unwrap();
        assert!(Arc::ptr_eq(&x, &y));
    }

    // The property slice 3 of #81 needs: a B made on one thread is readable on another.
    #[test]
    fn b_readable_on_another_thread() {
        let inner = tag_arr(nums(3));
        let outer = tag_arr(BqnArr::from_b_vec(vec![inner, B::m_f64(7.0)]));
        let bits = outer.0;
        let (shape, firsts, nested) = std::thread::spawn(move || {
            let o = B(bits);
            let arr = get_arr(o).expect("get_arr on a worker thread");
            let n = get_arr(arr.get(0).unwrap()).expect("nested array");
            (
                arr.shape.clone(),
                arr.get(1).unwrap().o2f(),
                (n.shape.clone(), (0..n.ia()).map(|i| n.get(i).unwrap().o2f()).collect::<Vec<_>>()),
            )
        })
        .join()
        .unwrap();
        assert_eq!(shape, vec![2]);
        assert_eq!(firsts, 7.0);
        assert_eq!(nested, (vec![3], vec![0.0, 1.0, 2.0]));
        // and the spawning thread still sees the same data
        assert_eq!(get_arr(outer).unwrap().shape, vec![2]);
    }

    #[test]
    fn val_clone_drop_round_trip_frees_at_zero() {
        // NOTE: the counter is global and tests run in parallel, so assert on a
        // value-local signal too: the Arc strong count seen through get_arr.
        let v = tag_arr_owned(nums(5));
        let w = v.clone();
        let a = get_arr(v.b()).unwrap();
        assert_eq!(Arc::strong_count(&a), 3); // v, w, a
        drop(v);
        assert_eq!(Arc::strong_count(&a), 2);
        assert_eq!(get_arr(w.b()).unwrap().shape, vec![5]);
        drop(a);
        drop(w); // last count: frees
    }

    #[test]
    fn freed_address_is_queued_when_tracking() {
        track_frees();
        let v = tag_arr_owned(nums(2));
        let b = v.b();
        drop(v);
        let freed = take_freed();
        assert!(key_freed(b.0, &freed));
        assert!(!key_freed(tag_device_bits_for_test(), &freed));
    }

    fn tag_device_bits_for_test() -> u64 {
        (7 << 3) | 2
    }

    #[test]
    fn non_arrays_are_noops() {
        let n = Val::plain(B::m_f64(3.0));
        let m = n.clone();
        drop(n);
        assert_eq!(m.b().o2f(), 3.0);
    }

    #[test]
    fn births_record_new_handles() {
        births_begin();
        let a = tag_arr(nums(1));
        let v = tag_arr_owned(nums(1));
        let born = births_end();
        assert!(born.contains(&a.0) && born.contains(&v.b().0));
        assert!(births_end().is_empty());
    }

    #[test]
    fn same_array_compares_allocation_not_flags() {
        let a = tag_arr(nums(2));
        let m = tag_arr_merge(nums(2));
        assert!(same_array(a, a) && !same_array(a, m));
        assert!(!same_array(B::m_f64(1.0), B::m_f64(1.0)));
    }

    #[test]
    fn born_since_nests() {
        let before = tag_arr(nums(1));
        let outer = births_mark();
        let a = tag_arr(nums(1));
        let inner = births_mark();
        let b = tag_arr(nums(1));
        assert!(born_since(inner, b) && !born_since(inner, a));
        births_release();
        // the inner span ending does not forget what the outer span saw
        assert!(born_since(outer, a) && born_since(outer, b) && !born_since(outer, before));
        births_release();
        assert!(!born_since(0, a), "recording stops with the last span");
    }

    // The quarantine (#160): a freed array stays allocated but any read panics.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "use after free of array handle")]
    fn quarantine_turns_bad_free_into_panic() {
        let v = tag_arr_owned(nums(3));
        let stale = v.b();
        drop(v);
        let _ = get_arr(stale);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn quarantine_does_not_flag_live_or_leaked_arrays() {
        let v = tag_arr_owned(nums(3));
        let w = v.clone();
        drop(v); // another count remains: not freed
        assert!(get_arr(w.b()).is_some());
        let b = w.leak();
        assert!(get_arr(b).is_some());
    }

    // #161: a copy read out of a slot-owned handle holds a count of its own (`share`),
    // or keeps one forever (`pin`), so the owner dropping its `Val` cannot free it.
    #[test]
    #[cfg(debug_assertions)]
    fn shared_and_pinned_handles_outlive_their_owner() {
        let owner = tag_arr_owned(nums(3));
        let b = owner.b();
        // SAFETY: `owner` holds a count for the whole test body up to its drop.
        let shared = unsafe { share(b) };
        pin(b);
        drop(owner);
        assert!(get_arr(shared.b()).is_some());
        drop(shared); // the pin still holds the array
        assert_eq!(get_arr(b).unwrap().ia(), 3);
        assert!(!DEAD.lock().unwrap().contains(&(host_ptr(b) as usize)));
    }

    // #161 stage 2b: an owning boxed array releases one count per host-array element.
    fn strong(b: B) -> usize {
        let a = get_arr(b).unwrap();
        Arc::strong_count(&a) - 1
    }

    fn owning(elems: Vec<B>) -> Val {
        let mut a = BqnArr::from_b_vec(elems);
        a.seal_counted();
        assert!(a.owns);
        tag_arr_owned(a)
    }

    #[test]
    fn owning_array_releases_elements_on_drop() {
        let e = tag_arr_owned(nums(3));
        let eb = e.b();
        // SAFETY: `e` holds a count for the whole test.
        let kept = unsafe { share(eb) };
        let outer = owning(vec![e.leak(), B::m_f64(2.0)]); // moves e's count into the array
        assert_eq!(strong(eb), 2);
        drop(outer);
        assert_eq!(strong(eb), 1, "the array released its count, `kept` still holds one");
        assert_eq!(get_arr(kept.b()).unwrap().shape, vec![3]);
    }

    #[test]
    fn clone_of_owning_array_pins_elements() {
        let e = tag_arr_owned(nums(2));
        let eb = e.b();
        let outer = owning(vec![e.leak()]);
        let copy = (*get_arr(outer.b()).unwrap()).clone();
        assert!(!copy.owns);
        assert_eq!(strong(eb), 2);
        drop(outer);
        assert_eq!(strong(eb), 1, "the clone's pin keeps the element alive");
        drop(copy);
        assert_eq!(get_arr(eb).unwrap().shape, vec![2]);
    }

    #[test]
    fn non_owning_array_releases_nothing() {
        let e = tag_arr_owned(nums(2));
        let eb = e.b();
        let outer = tag_arr_owned(BqnArr::from_b_vec(vec![eb]));
        drop(outer);
        assert_eq!(strong(eb), 1);
        drop(e);
    }

    #[test]
    fn deeply_nested_owning_chain_drops_without_recursion() {
        let mut cur = tag_arr_owned(nums(1));
        // NOTE: Miri is ~1000x slower; the native run proves the no-recursion claim, Miri the soundness.
        let depth = if cfg!(miri) { 500 } else { 200_000 };
        for _ in 0..depth {
            cur = owning(vec![cur.leak()]);
        }
        drop(cur); // would overflow the native stack if the release recursed
    }
}
