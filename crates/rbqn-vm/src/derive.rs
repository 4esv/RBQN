use std::sync::{Arc, OnceLock};

use rbqn_core::{B, FUN_TAG, MD1_TAG, MD2_TAG, tagu64};

use crate::block::Block;
use crate::vm::Slot;
use crate::scope::Scope;

// --- Global state for system functions ---

/// Global BQN runtime state for •BQN re-evaluation.
/// Set after bootstrap completes.
pub static SYS_RUNTIME: std::sync::LazyLock<Mutex<Option<SysRuntime>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// Snapshot of what •BQN needs to evaluate code.
pub struct SysRuntime {
    pub compiler: B,
    pub runtime: Vec<B>,
    pub formatter: Option<(B, B)>,
    /// Compiler generator: `compgen glyphs` builds a compiler for a custom primitive set (•ReBQN).
    pub compgen: B,
}

/// Set the global runtime state for •BQN (called after bootstrap).
pub fn set_sys_runtime(compiler: B, runtime: Vec<B>, formatter: Option<(B, B)>) {
    *SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = Some(SysRuntime {
        compiler,
        runtime,
        formatter,
        compgen: B::SENTINEL,
    });
}

/// Register the compiler generator used by •ReBQN's `primitives` option.
pub fn set_sys_compgen(compgen: B) {
    if let Some(rt) = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        rt.compgen = compgen;
    }
}

/// Global •args value — set before executing any user code.
pub static SYS_ARGS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// Global •path value — set from the file path being executed, or "" for -e/-p.
pub static SYS_PATH: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// Global •name value — basename of current file, or "" for -e/-p.
pub static SYS_NAME: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// Set •args from a slice of strings.
pub fn set_sys_args(args: &[String]) {
    let arr = rbqn_core::array::BqnArr::from_b_vec(
        args.iter().map(|s| str_to_b(s)).collect()
    );
    *SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(crate::vm::tag_arr(arr));
}

/// Import cache: maps canonical file path to the cached result B value.
/// SENTINEL is used as a "currently loading" sentinel to detect circular imports.
static IMPORT_CACHE: std::sync::LazyLock<Mutex<HashMap<String, B>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Set •path and •name from the executing file path.
/// •path is the file's directory with a trailing slash (spec/system.md#•path);
/// "" stays "" for -e/-p/stdin.
pub fn set_sys_path(path: &str) {
    let dir = std::path::Path::new(path)
        .parent()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    set_sys_dir(&dir);

    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    *SYS_NAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(str_to_b(name));
}

/// Set •path to directory `dir` (trailing slash added), leaving •name empty.
pub fn set_sys_dir(dir: &str) {
    let mut d = dir.to_string();
    if !d.is_empty() && !d.ends_with('/') {
        d.push('/');
    }
    *SYS_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(str_to_b(&d));
    *SYS_NAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(str_to_b(""));
}

// NOTE: BQN primitive glyphs in fruntime order (0-63).
// Used for human-readable trace output when RBQN_PRIM_TRACE is set.
const PRIM_GLYPHS: &str = "+-×÷⋆√⌊⌈|¬∧∨<>≠=≤≥≡≢⊣⊢⥊∾≍⋈↑↓↕«»⌽⍉/⍋⍒⊏⊑⊐⊒∊⍷⊔!˙˜˘¨⌜⁼´˝`∘○⊸⟜⌾⊘◶⎉⚇⍟⎊";

// GPU dispatch hooks — set from main.rs after gpu_runtime::init().
// Using OnceLock so they can be set once and read from multiple threads without locking.
type GpuMatMulFn = fn(w: B, x: B) -> Option<B>;
type GpuSoftmaxFn = fn(x: B) -> Option<B>;

static GPU_MATMUL_HOOK: OnceLock<GpuMatMulFn> = OnceLock::new();
static GPU_SOFTMAX_HOOK: OnceLock<GpuSoftmaxFn> = OnceLock::new();

pub fn register_gpu_matmul(f: GpuMatMulFn) { let _ = GPU_MATMUL_HOOK.set(f); }
pub fn register_gpu_softmax(f: GpuSoftmaxFn) { let _ = GPU_SOFTMAX_HOOK.set(f); }

// NOTE: •gpu namespace hooks: the f32 kernels run unconditionally (no size
// threshold, no exactness gate). Arguments are resident or validated numeric
// host arrays; results are resident (issue #14). None means no device; •gpu
// then errors.
type GpuF32MatMulFn = fn(w: B, x: B, m: usize, k: usize, n: usize) -> Option<B>;
type GpuF32SoftmaxFn = fn(x: B) -> Option<B>;
type GpuTensorFn = fn(x: B) -> Option<B>;
type GpuAvailableFn = fn() -> bool;

static GPU_F32_MATMUL_HOOK: OnceLock<GpuF32MatMulFn> = OnceLock::new();
static GPU_F32_SOFTMAX_HOOK: OnceLock<GpuF32SoftmaxFn> = OnceLock::new();
static GPU_TENSOR_HOOK: OnceLock<GpuTensorFn> = OnceLock::new();
static GPU_AVAILABLE_HOOK: OnceLock<GpuAvailableFn> = OnceLock::new();

pub fn register_gpu_f32_matmul(f: GpuF32MatMulFn) { let _ = GPU_F32_MATMUL_HOOK.set(f); }
pub fn register_gpu_f32_softmax(f: GpuF32SoftmaxFn) { let _ = GPU_F32_SOFTMAX_HOOK.set(f); }
pub fn register_gpu_tensor(f: GpuTensorFn) { let _ = GPU_TENSOR_HOOK.set(f); }
pub fn register_gpu_available(f: GpuAvailableFn) { let _ = GPU_AVAILABLE_HOOK.set(f); }

// NOTE: monadic `- ÷ ⌊ ⌈ |` on a resident value builds a lazy fused node
// instead of downloading (issue #15). Called only when x is resident.
type GpuResidentMonadFn = fn(glyph: &str, x: B) -> Option<B>;
static GPU_RESIDENT_MONAD_HOOK: OnceLock<GpuResidentMonadFn> = OnceLock::new();
pub fn register_gpu_resident_monad(f: GpuResidentMonadFn) { let _ = GPU_RESIDENT_MONAD_HOOK.set(f); }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DerivedKind {
    Fork,
    Atop,
    Md1D,
    Md2D,
    Md2PartialL,  // MD2L: has m2 (g) and left operand (f), needs right operand
    Md2PartialR,  // MD2R: has m2 (g) and right operand (h), needs left operand
    FunBlock,
    Md1Block,
    Md2Block,
    NativeFn { prim_idx: usize },
    NativeMd1 { prim_idx: usize },
    NativeMd2 { prim_idx: usize },
    SysFn { sys_idx: u32 },
    LazyInvReg,   // Lazy inverse-reg wrapper: f = original function
    LazyInvSwap,  // Lazy inverse-swap wrapper: f = original function
    InvBlock,     // Function block inverse body: bl has inv_x_body / inv_w_body
    InvMd1Block,  // 1-modifier block inverse: bl=modifier block, f=operand fn
    InvMd2Block,  // 2-modifier block inverse: bl=modifier block, f=left operand, h=right operand
    ScanInv,      // Scan inverse (F`⁼): f=F (the scan operand), c1/c2 compute scan undone
    FfiFn { spec_id: usize },  // FFI function: calls a C function via libffi
    PtrFn { ptr_id: usize, op: u8 },  // FFI pointer-object method (Read Write Add Sub Cast Field)
}

#[derive(Debug)]
pub struct Derived {
    pub kind: DerivedKind,
    pub f: B,
    pub g: B,
    pub h: B,
    pub bl: Option<Arc<Block>>,
    pub sc: Option<std::rc::Rc<Scope>>,
}

static DERIVED_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Derived objects created under the id of a freed one, and freed ones, on any thread.
static DERIVED_REUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DERIVED_FREED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Derived objects created so far on any thread.
pub fn derived_allocated() -> u64 {
    use std::sync::atomic::Ordering::Relaxed;
    DERIVED_COUNTER.load(Relaxed) - 1 + DERIVED_REUSED.load(Relaxed)
}

/// Derived objects in the stores of all threads now.
pub fn derived_live() -> u64 {
    derived_allocated() - DERIVED_FREED.load(std::sync::atomic::Ordering::Relaxed)
}

fn next_derived_id() -> u64 {
    DERIVED_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn store_derived(d: Derived) -> u64 {
    let id = store_unrecorded(d);
    crate::region::derived_born(id);
    id
}

/// `store_derived` for an object that outlives an open region.
fn store_unrecorded(d: Derived) -> u64 {
    let d = std::rc::Rc::new(d);
    DERIVED_STORE.with(|s| {
        let mut s = s.borrow_mut();
        let id = match s.free.pop() {
            Some(id) => {
                DERIVED_REUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                id
            }
            None => next_derived_id(),
        };
        let i = id as usize;
        if s.objs.len() <= i {
            s.objs.resize(i + 1, None);
        }
        s.objs[i] = Some(d);
        id
    })
}

/// Drop derived objects nothing can reach any more (#174) and reuse their ids. Under the
/// quarantine ids are not reused, so a missed reference throws instead of calling another
/// function.
pub(crate) fn free_derived(ids: impl Iterator<Item = u64>) {
    let reuse = !rbqn_core::arrstore::quarantine_enabled();
    let mut gone = Vec::new(); // dropped after the store borrow ends
    DERIVED_STORE.with(|s| {
        let mut s = s.borrow_mut();
        for id in ids {
            if let Some(d) = s.objs.get_mut(id as usize).and_then(Option::take) {
                gone.push(d);
                if reuse {
                    s.free.push(id);
                }
                SCALAR_OP.with(|t| {
                    if let Some(op) = t.borrow_mut().get_mut(id as usize) {
                        *op = 0xFF;
                    }
                });
            }
        }
    });
    STRUCT_DERIVED.with(|t| t.borrow_mut().short_lived.clear());
    DERIVED_FREED.fetch_add(gone.len() as u64, std::sync::atomic::Ordering::Relaxed);
}

/// Runtime functions the interpreter calls from native code (inverses, `⌾`, `⚇`).
pub(crate) fn native_callbacks() -> impl Iterator<Item = B> {
    [&INV_REG_FN, &INV_SWAP_FN]
        .map(|m| *m.lock().unwrap_or_else(|e| e.into_inner()))
        .into_iter()
        .chain(crate::modifiers::rt_fallbacks())
        .flatten()
}

/// Derived object by id, or None for an unknown id.
pub fn try_get_derived(id: u64) -> Option<std::rc::Rc<Derived>> {
    DERIVED_STORE.with(|s| s.borrow().objs.get(id as usize).and_then(|d| d.clone()))
}

pub fn get_derived(id: u64) -> std::rc::Rc<Derived> {
    try_get_derived(id)
        .unwrap_or_else(|| rbqn_core::error::throw("Invalid derived object reference"))
}

use std::collections::HashMap;
use std::sync::Mutex;

// NOTE: Stores are thread-local: the interpreter runs on one thread (no spawn, no
// rayon, GPU and FFI calls are synchronous on the caller's thread). Every borrow
// below is a single insert or get+Arc clone that runs no user code and cannot
// panic, so catch_unwind (⎊) can never observe a live borrow.
// ManuallyDrop: skip a teardown walk at exit.
struct DerivedStore {
    /// Indexed by id; slots this thread did not allocate stay None.
    objs: Vec<Option<std::rc::Rc<Derived>>>,
    /// Ids `free_derived` emptied, for this thread to use again.
    free: Vec<u64>,
}

std::thread_local! {
    static DERIVED_STORE: std::mem::ManuallyDrop<std::cell::RefCell<DerivedStore>> = const {
        std::mem::ManuallyDrop::new(std::cell::RefCell::new(DerivedStore { objs: Vec::new(), free: Vec::new() }))
    };
}

// Global inverse lookup functions, set by setInv callback during bootstrap.
// INV_REG_FN: called as c1(inv_reg_fn, func) to get the regular inverse of func
// INV_SWAP_FN: called as c1(inv_swap_fn, func) to get the swap inverse of func
static INV_REG_FN: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));
static INV_SWAP_FN: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

// NOTE: runtime1 (setInv tables, BQN ⌾ and ⚇) is built on first use rather than at
// startup (#20). The host registers the builder; ensure_rt1 runs it once per thread,
// since its values live in this thread's DERIVED_STORE.
static RT1_INIT: OnceLock<fn()> = OnceLock::new();
std::thread_local! {
    static RT1_STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn register_rt1_init(f: fn()) {
    let _ = RT1_INIT.set(f);
}

/// Run the registered runtime1 builder if this thread has not run it yet.
pub fn ensure_rt1() {
    if !RT1_STARTED.with(|s| s.replace(true))
        && let Some(f) = RT1_INIT.get() {
            crate::region::unrecorded(f);
        }
}

/// Store the BQN inverse lookup function (called from setInvReg system fn).
pub fn set_inv_reg_fn(f: B) {
    *INV_REG_FN.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Store the BQN inverse swap function (called from setInvSwap system fn).
pub fn set_inv_swap_fn(f: B) {
    *INV_SWAP_FN.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// Look up the regular inverse of a function using the BQN runtime's inverse tables.
pub fn inv_reg(func: B) -> B {
    if func.is_fun() {
        let id = (func.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);

        // Fast path: native primitive inverse
        if let DerivedKind::NativeFn { prim_idx } = d.kind
            && let Some(inv) = native_inverse_reg(prim_idx) {
                return inv;
            }

        // Block inverse: check for inverse header bodies (𝕊⁼: or 𝕊⁼𝕨:)
        if d.kind == DerivedKind::FunBlock
            && let Some(ref bl) = d.bl {
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[INV_REG FunBlock] inv_m={} inv_x={} inv_w={}",
                        bl.inv_m_body.is_some(), bl.inv_x_body.is_some(), bl.inv_w_body.is_some());
                }
                if bl.inv_m_body.is_some() || bl.inv_x_body.is_some() || bl.inv_w_body.is_some() {
                    let psc = d.sc.clone().unwrap();
                    return m_inv_block(bl.clone(), psc);
                }
            }

        // Md1D modifier block inverse: check if the modifier has inverse bodies (𝔽_𝕣⁼𝕩: etc.)
        if d.kind == DerivedKind::Md1D {
            let modifier = d.g;
            if modifier.is_md1() {
                let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                let md = get_derived(mid);

                // ˜ (prim 45): inv_reg(F˜) = inv_swap(F).
                // NOTE: Don't intercept natively — native_inverse_swap only handles monadic.
                // For dyadic (w F˜⁼ x), the BQN runtime handles both cases correctly.
                // Only intercept for block functions with explicit inverse bodies.
                if md.kind == (DerivedKind::NativeMd1 { prim_idx: 45 })
                    && d.f.is_fun() {
                        let fid = (d.f.0 & 0xFFFFFFFFFFFF) >> 3;
                        let fd = get_derived(fid);
                        if fd.kind == DerivedKind::FunBlock
                            && let Some(ref bl) = fd.bl
                                && (bl.inv_w_body.is_some() || bl.inv_x_body.is_some()) {
                                    return inv_swap(d.f);
                                }
                    }
                    // Fall through to BQN runtime for all native F˜⁼

                // ˘ (prim 46): only handle <˘⁼ = >˘ (enclose-cells inverse is merge-cells).
                // General F˘⁼ is NOT valid — fall through to BQN runtime which will error.
                if md.kind == (DerivedKind::NativeMd1 { prim_idx: 46 }) {
                    let is_enclose = d.f.is_fun() && {
                        let fid = (d.f.0 & 0xFFFFFFFFFFFF) >> 3;
                        matches!(get_derived(fid).kind, DerivedKind::NativeFn { prim_idx: 12 })
                    };
                    if is_enclose {
                        let cells_md1 = m_native_md1(46); // ˘
                        let merge_fn = m_native_fn(13); // >
                        return m_md1d(cells_md1, merge_fn);
                    }
                    // General F˘⁼ — fall through to BQN runtime
                }

                // ` (prim 52): inv_reg(F`) = ScanInv(F) — native scan inverse
                // This intercepts scan-inverse before the BQN runtime, avoiding issues
                // with the runtime's scan inverse not handling rank>1 arrays correctly.
                if md.kind == (DerivedKind::NativeMd1 { prim_idx: 52 }) {
                    return m_scan_inv(d.f);
                }

                if md.kind == DerivedKind::Md1Block
                    && let Some(ref bl) = md.bl
                        && (bl.inv_m_body.is_some() || bl.inv_x_body.is_some()) {
                            let psc = md.sc.clone().unwrap();
                            return m_inv_md1_block(bl.clone(), psc, d.f);
                        }
            }
        }

        // Md2D modifier block inverse: check if the modifier has inverse bodies.
        if d.kind == DerivedKind::Md2D {
            let modifier = d.g;
            if modifier.is_md2() {
                let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                let md = get_derived(mid);
                if md.kind == DerivedKind::Md2Block
                    && let Some(ref bl) = md.bl
                        && (bl.inv_m_body.is_some() || bl.inv_x_body.is_some()) {
                            let psc = md.sc.clone().unwrap();
                            return m_inv_md2_block(bl.clone(), psc, d.f, d.h);
                        }
            }
        }

        // NOTE: Md2D inverses (e.g., val⊸⊏⁼) are handled by the BQN runtime's
        // inverse resolver (INV_REG_FN), not natively. The native md2d_inverse_reg
        // was computing wrong results (e.g., val⊸(⊏⁼) instead of val⊏˜⁼).
        // CBQN uses fn_ix dispatch tables which we don't have, so we fall through.
    }

    // Fall through to BQN runtime resolver
    ensure_rt1();
    let reg_fn = INV_REG_FN.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(||
        rbqn_core::error::throw("⁼: inverse system not initialized (setInv not called)")
    );
    c1(reg_fn, func)
}


/// Look up the swap inverse of a function using the BQN runtime's inverse tables.
pub fn inv_swap(func: B) -> B {
    // Check for known native swap inverses first
    if func.is_fun() {
        let id = (func.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);
        if let DerivedKind::NativeFn { prim_idx } = d.kind
            && let Some(inv) = native_inverse_swap(prim_idx) {
                return inv;
            }

        // Block swap inverse: check for inv_w_body (B˜⁼: header) or inv_x_body
        if d.kind == DerivedKind::FunBlock
            && let Some(ref bl) = d.bl
                && (bl.inv_w_body.is_some() || bl.inv_x_body.is_some()) {
                    // Create an InvBlock that for c1 uses inv_x_body and for c2 uses inv_w_body
                    let psc = d.sc.clone().unwrap();
                    return m_inv_block(bl.clone(), psc);
                }

        // Md1D swap inverse: check if the modifier is a Md1Block with inv_w_body (𝔽_𝕣˜⁼: header)
        if d.kind == DerivedKind::Md1D {
            let modifier = d.g;
            if modifier.is_md1() {
                let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                let md = get_derived(mid);
                if md.kind == DerivedKind::Md1Block
                    && let Some(ref bl) = md.bl
                        && (bl.inv_w_body.is_some() || bl.inv_x_body.is_some()) {
                            // Create an InvMd1Block using the dyadic inverse body
                            let psc = md.sc.clone().unwrap();
                            return m_inv_md1_block(bl.clone(), psc, d.f);
                        }
            }
        }
    }
    ensure_rt1();
    let swap_fn = INV_SWAP_FN.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(||
        rbqn_core::error::throw("⁼: inverse system not initialized (setInv not called)")
    );
    c1(swap_fn, func)
}

/// Known inverses for native primitives (regular inverse: F⁼).
/// Returns the inverse function as a B value, or None if not known.
/// fruntime layout: 0:+ 1:- 2:× 3:÷ 4:⋆ 5:√ 6:⌊ 7:⌈ 8:| 9:¬
///   10:∧ 11:∨ 12:< 13:> 20:⊣ 21:⊢ 22:⥊ 31:⌽ 32:⍉
fn native_inverse_reg(prim_idx: usize) -> Option<B> {
    // NOTE: These are monadic inverses (F⁼ x = inverse of F applied to x)
    // For dyadic F: w F⁼ x means "find y such that w F y = x"
    match prim_idx {
        // NOTE: +⁼ falls through to BQN runtime — the runtime returns -˜ as dyadic inverse
        // and + as monadic inverse. Returning + here would break dyadic char arithmetic.
        // 0 => Some(m_native_fn(0)),   // +⁼ = + (identity) — REMOVED: let runtime handle
        1 => Some(m_native_fn(1)),   // -⁼ = - (negate is its own inverse)
        // NOTE: ×⁼ (prim 2): monadic × = signum, not reliably invertible.
        // Remove: return None, let BQN runtime report an error.
        3 => Some(m_native_fn(3)),   // ÷⁼ = ÷ (reciprocal is its own inverse)
        // NOTE: ⋆⁼ (prim 4): ⋆ x = e^x, so ⋆⁼ x = ln(x). Use sys_fn 202 (log).
        4 => Some(m_sys_fn(202)),    // ⋆⁼ = ln (natural log)
        // NOTE: √⁼ (prim 5): √ x = x^0.5, so √⁼ x = x^2. Use sys_fn 203 (square).
        5 => Some(m_sys_fn(203)),    // √⁼ = x^2 (square)
        9 => Some(m_native_fn(9)),   // ¬⁼ = ¬ (not is its own inverse)
        12 => Some(m_sys_fn(206)),    // <⁼ = unbox (extract from rank-0 array)
        13 => Some(m_native_fn(12)), // >⁼ = < (box)
        // NOTE: ⊣ monadic is identity (⊣ x = x), so ⊣⁼ x = x. But dyadic w⊣⁼x has no inverse
        // (⊣ always returns 𝕨, ignoring 𝕩, so there's no unique 𝕩). Let the BQN runtime error.
        // 20 => Some(m_native_fn(20)), // REMOVED: BQN runtime errors on w⊣⁼x (no inverse)
        21 => Some(m_native_fn(21)), // ⊢⁼ = ⊢
        // NOTE: ⌽⁼ monadic = ⌽, but dyadic n⌽⁼ x = (-n)⌽ x (not n⌽ x).
        // Returning ⌽ breaks dyadic. Let BQN runtime handle ⌽⁼ correctly.
        // 31 => Some(m_native_fn(31)), // REMOVED: BQN runtime handles n⌽⁼ x = (-n)⌽ x
        // NOTE: ⍉⁼ uses sys_fn 205: self-inverse for rank≤2, moves first axis to last for rank>2.
        32 => Some(m_sys_fn(205)), // ⍉⁼ = inverse transpose
        33 => Some(m_sys_fn(201)),   // /⁼ = inverse of indices (counts from sorted indices)
        37 => Some(m_native_fn(24)), // ⊑⁼ = ≍ (solo: first inverse wraps in 1-element array)
        _ => None,
    }
}

/// Known swap inverses for native primitives (w F˜⁼ x or similar).
/// Monadic F˜⁼ x: inverse of (F˜ x = x F x).
/// Dyadic w F˜⁼ x: inverse of (w F˜ x = x F w), i.e. find y: x F y = w F˜ x
fn native_inverse_swap(prim_idx: usize) -> Option<B> {
    match prim_idx {
        // NOTE: +˜ x = x+x = 2x, so +˜⁼ x = x÷2. Dyadic: w+˜⁼x = x-w (subtract).
        // The sys_fn 204 handles the monadic case (x÷2). The BQN runtime handles dyadic.
        0 => Some(m_sys_fn(204)),    // +˜⁼ monadic = x÷2; dyadic handled by runtime
        // NOTE: -˜ dyadically: w-˜⁼x = x+w (add). Return +.
        1 => Some(m_native_fn(0)),   // -˜⁼ = + (w-˜⁼x means x+w)
        // NOTE: ×˜⁼: monadic √x, dyadic x÷w. The BQN runtime handles both correctly.
        // Don't intercept — let inv_swap_fn (BQN runtime) handle this.
        // 2 => Some(m_native_fn(5)),  // REMOVED: runtime handles both cases correctly
        // NOTE: ÷˜⁼ dyadically: w÷˜⁼x = x×w (multiply).
        3 => Some(m_native_fn(2)),   // ÷˜⁼ = × (w÷˜⁼x = x×w)
        // NOTE: ⋆˜⁼ dyadically: w⋆˜⁼x = w√x (w-th root of x). Return √.
        4 => Some(m_native_fn(5)),   // ⋆˜⁼ = √ (w⋆˜⁼x = w√x)
        // NOTE: √˜⁼ dyadic: w(√˜)⁼x — find y such that w(√˜)y = x, i.e., y√w = x, i.e., w^(1/y) = x.
        // Solving: 1/y = log_w(x) = ln(x)/ln(w), so y = ln(w)/ln(x).
        // Use sys_fn 207 for the dyadic case: w(√˜⁼)x = ln(w)/ln(x).
        5 => Some(m_sys_fn(207)),   // √˜⁼ dyadic: ln(w)/ln(x)
        _ => None,
    }
}

// NOTE: Trains and modifier applications are hash-consed (#174). The VM builds a
// fresh `F¨`, `F∘G` or `(F G H)` every time such an expression is evaluated, and
// a program's derived objects are never freed. Equal parts give the same object: a
// Derived is immutable, and function equality is structural anyway. Only parts whose
// bits name the same value as long as the object lives are keys: numbers, characters
// and function/modifier ids (a freed id is reused, but only once every object made of
// it is freed too: `region.rs`). An array or
// namespace operand is not (a freed array's address can come back), so those
// derived objects are built fresh as before.
std::thread_local! {
    static STRUCT_DERIVED: std::cell::RefCell<StructTables> = std::cell::RefCell::new(StructTables::default());
}

#[derive(Default)]
struct StructTables {
    kept: rbqn_core::arrstore::IdMap<u64>,
    /// Objects of the open compile region, which `free_derived` empties.
    short_lived: rbqn_core::arrstore::IdMap<u64>,
}

/// Entries kept before the hash-cons table starts over (objects stay valid; only
/// sharing with older ones is lost). Bounds the table when operands are fresh closures.
const STRUCT_DERIVED_MAX: usize = 1 << 16;

#[inline]
fn stable_part(b: B) -> bool {
    b.0 == B::SENTINEL.0 || b.is_f64() || b.is_c32() || b.is_fun() || b.is_md()
}

fn m_structural(kind: DerivedKind, f: B, g: B, h: B) -> u64 {
    let tag = match kind {
        DerivedKind::Fork => 0u64,
        DerivedKind::Atop => 1,
        DerivedKind::Md1D => 2,
        DerivedKind::Md2D => 3,
        _ => unreachable!("m_structural: {kind:?}"),
    };
    if !(stable_part(f) && stable_part(g) && stable_part(h)) {
        return store_derived(Derived { kind, f, g, h, bl: None, sc: None });
    }
    // One u64 key: mix the four parts (IdMap hashes u64 keys); the stored entry
    // keeps the full parts so a hash collision can never alias two objects.
    let key = [tag, f.0, g.0, h.0].iter().fold(0x243F_6A88_85A3_08D3u64, |k, &p| {
        (k ^ p).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
    });
    let same = |id: &u64| {
        try_get_derived(*id).is_some_and(|d| d.kind == kind && [d.f.0, d.g.0, d.h.0] == [f.0, g.0, h.0])
    };
    let recording = crate::region::recording();
    let found = STRUCT_DERIVED.with(|t| {
        let t = t.borrow();
        let short = || t.short_lived.get(&key).copied().filter(same);
        t.kept.get(&key).copied().filter(same).or_else(|| if recording { short() } else { None })
    });
    if let Some(id) = found {
        return id;
    }
    let d = Derived { kind, f, g, h, bl: None, sc: None };
    // The compiler makes most of its trains of its own functions, so the next compile makes
    // the same ones: those are kept. A part born in the open region goes with the region,
    // and so does a train with a number, as numbers can come from the source text.
    let short = recording && (crate::region::any_born([f, g, h]) || [f, g, h].iter().any(|b| b.is_f64() || b.is_c32()));
    let id = if short { store_derived(d) } else { store_unrecorded(d) };
    STRUCT_DERIVED.with(|t| {
        let mut t = t.borrow_mut();
        let t = if short { &mut t.short_lived } else { &mut t.kept };
        if t.len() >= STRUCT_DERIVED_MAX {
            t.clear();
        }
        t.insert(key, id);
    });
    id
}

pub fn m_fork(f: B, g: B, h: B) -> B {
    tagu64(m_structural(DerivedKind::Fork, f, g, h) << 3, FUN_TAG)
}

pub fn m_atop(g: B, h: B) -> B {
    tagu64(m_structural(DerivedKind::Atop, B::SENTINEL, g, h) << 3, FUN_TAG)
}

pub fn m_md1d(m1: B, f: B) -> B {
    tagu64(m_structural(DerivedKind::Md1D, f, m1, B::SENTINEL) << 3, FUN_TAG)
}

pub fn m_md2d(m2: B, f: B, g: B) -> B {
    tagu64(m_structural(DerivedKind::Md2D, f, m2, g) << 3, FUN_TAG)
}

/// MD2L: partial 2-modifier application with left operand.
/// m2 is stored in g, left operand f is stored in f. When given right operand g via m1_d,
/// produces m2_d(m2, f, g).
pub fn m_md2_partial_l(m2: B, f: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::Md2PartialL,
        f, g: m2, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, MD1_TAG)
}

/// MD2R: partial 2-modifier application with right operand.
/// m2 is stored in g, right operand g is stored in h. When given left operand f via m1_d,
/// produces m2_d(m2, f, g).
pub fn m_md2_partial_r(m2: B, g: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::Md2PartialR,
        f: B::SENTINEL, g: m2, h: g,
        bl: None, sc: None,
    });
    tagu64(id << 3, MD1_TAG)
}

pub fn m_fun_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::FunBlock,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, FUN_TAG)
}

/// Create an inverse-block wrapper. When called (c1 or c2), executes the block's
/// inv_m_body (monadic) or inv_w_body/inv_x_body (dyadic) header body.
pub fn m_inv_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::InvBlock,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, FUN_TAG)
}

/// Create an inverse 1-modifier-block wrapper.
/// bl = the modifier block (with inv_m_body), f = operand function.
/// When called, executes bl.inv_m_body with [self, x, w?, modifier, operand] args.
pub fn m_inv_md1_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>, operand: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::InvMd1Block,
        f: operand, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, FUN_TAG)
}

/// Create an inverse 2-modifier-block wrapper.
/// bl = the modifier block (with inv_m_body), f = left operand, h = right operand.
pub fn m_inv_md2_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>, f_operand: B, g_operand: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::InvMd2Block,
        f: f_operand, g: B::SENTINEL, h: g_operand,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, FUN_TAG)
}

pub fn m_md1_block_val(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::Md1Block,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, MD1_TAG)
}

pub fn m_md2_block_val(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::Md2Block,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl), sc: Some(psc),
    });
    tagu64(id << 3, MD2_TAG)
}

std::thread_local! {
    // PERF: derived id -> scalar-arithmetic primitive index (0..=17), 0xFF otherwise.
    // Lets c1/c2 skip the derived-store lookup for number-number primitive calls.
    static SCALAR_OP: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[inline(always)]
fn scalar_op_of(f: B) -> u8 {
    if !f.is_fun() { return 0xFF; }
    let id = ((f.0 & 0xFFFFFFFFFFFF) >> 3) as usize;
    SCALAR_OP.with(|t| t.borrow().get(id).copied().unwrap_or(0xFF))
}

/// Number-number primitive call without the derived store or pervasion machinery.
#[inline(always)]
pub fn try_scalar_c2(f: B, w: B, x: B) -> Option<B> {
    if !(w.is_num() && x.is_num()) { return None; }
    let op = scalar_op_of(f);
    if op < 18 {
        Some(B::m_f64(rbqn_prim::arith_dyad::scalar_dyad(op, w.o2f(), x.o2f())))
    } else {
        None
    }
}

#[inline(always)]
pub fn try_scalar_c1(f: B, x: B) -> Option<B> {
    if !x.is_num() { return None; }
    let op = scalar_op_of(f);
    if op < 10 {
        Some(B::m_f64(rbqn_prim::arith_monad::scalar_monad(op, x.o2f())))
    } else {
        None
    }
}

pub fn m_native_fn(idx: usize) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::NativeFn { prim_idx: idx },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    if idx < 18 {
        SCALAR_OP.with(|t| {
            let mut v = t.borrow_mut();
            if v.len() <= id as usize { v.resize(id as usize + 1, 0xFF); }
            v[id as usize] = idx as u8;
        });
    }
    tagu64(id << 3, FUN_TAG)
}

pub fn m_native_md1(idx: usize) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::NativeMd1 { prim_idx: idx },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, MD1_TAG)
}

pub fn m_native_md2(idx: usize) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::NativeMd2 { prim_idx: idx },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, MD2_TAG)
}

/// Create a scan-inverse wrapper. When called (c1 or c2), undoes the scan using F.
/// c1(ScanInv, x): monadic scan inverse — result[0]=x[0], result[i] = x[i] F⁼ x[i-1]
/// c2(ScanInv, w, x): dyadic scan inverse — result[0]=x[0] F⁼ w, result[i] = x[i] F⁼ x[i-1]
pub fn m_scan_inv(f: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::ScanInv,
        f, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

/// Create a lazy inverse-reg wrapper. When called (c1 or c2), resolves the inverse
/// of `original` using the BQN runtime's inverse tables, then calls it.
pub fn m_lazy_inv_reg(original: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::LazyInvReg,
        f: original, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

/// Create a lazy inverse-swap wrapper.
pub fn m_lazy_inv_swap(original: B) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::LazyInvSwap,
        f: original, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

pub fn m_sys_fn(idx: u32) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::SysFn { sys_idx: idx },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

pub fn m_ptr_fn(ptr_id: usize, op: u8) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::PtrFn { ptr_id, op },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

pub fn m_ffi_fn(spec_id: usize) -> B {
    let id = store_derived(Derived {
        kind: DerivedKind::FfiFn { spec_id },
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: None, sc: None,
    });
    tagu64(id << 3, FUN_TAG)
}

pub fn m1_d(m: B, f: B) -> B {
    if m.is_md1() {
        // NOTE: For immediate 1-modifier blocks (imm=true), execute the block
        // immediately with args [𝕣, 𝕗]. This matches CBQN's md1Bl_d which calls
        // execBlock(bl, bl->bodies[0], sc, 2, {m, f}) for immediate modifiers.
        let mid = (m.0 & 0xFFFFFFFFFFFF) >> 3;
        let md = get_derived(mid);
        if md.kind == DerivedKind::Md1Block {
            let bl = md.bl.as_ref().unwrap().clone();
            if bl.imm {
                let psc = md.sc.as_ref().unwrap().clone();
                let body = bl.bodies[0].clone();
                return crate::vm::exec_block_with_args(&bl, &body, psc.clone(), &[m, f]);
            }
        }
        m_md1d(m, f)
    } else {
        rbqn_core::error::throw("Interpreting non-1-modifier as 1-modifier");
    }
}

pub fn m2_d(m: B, f: B, g: B) -> B {
    if m.is_md2() {
        // NOTE: For immediate 2-modifier blocks (imm=true), execute the block
        // immediately with args [𝕣, 𝕗, 𝕘]. This matches CBQN's md2Bl_d which calls
        // execBlock(bl, bl->bodies[0], sc, 3, {m, f, g}) for immediate modifiers.
        let mid = (m.0 & 0xFFFFFFFFFFFF) >> 3;
        let md = get_derived(mid);
        if md.kind == DerivedKind::Md2Block {
            let bl = md.bl.as_ref().unwrap().clone();
            if bl.imm {
                let psc = md.sc.as_ref().unwrap().clone();
                let body = bl.bodies[0].clone();
                return crate::vm::exec_block_with_args(&bl, &body, psc.clone(), &[m, f, g]);
            }
        }
        m_md2d(m, f, g)
    } else {
        rbqn_core::error::throw("Interpreting non-2-modifier as 2-modifier");
    }
}

// ============================================================
// Owned/Borrowed calls from the VM value stack (#160)
// ============================================================

// NOTE: purity shares the SCALAR_OP table (one TLS lookup per call): entries below 18 are
// scalar primitives (pure), PURE_YES / PURE_NO are classified others, and the default
// 0xFF means not classified yet. `op < 18` and `op < 10` tests elsewhere are unaffected.
const PURE_YES: u8 = 0xFD;
const PURE_NO: u8 = 0xFE;

/// A function whose whole evaluation is native Rust over its arguments: only
/// primitives and the listed native modifiers, with data or such functions as
/// operands. It runs no user code, so it stores nothing anywhere: every array it
/// creates is reachable only through its result, and its arguments are only read.
/// Anything else (blocks, system functions, FFI, `⌾` `⚇` `⁼` `⎊`, ...) is not,
/// and the VM leaks the arguments it passes there.
fn is_pure_native(f: B) -> bool {
    if f.is_md() {
        return false;
    }
    if !f.is_fun() {
        // data operand (a number, an array, `·`)
        return true;
    }
    let id = ((f.0 & 0xFFFFFFFFFFFF) >> 3) as usize;
    match scalar_op_of(f) {
        PURE_NO => return false,
        PURE_YES | 0..=17 => return true,
        _ => {}
    }
    let d = get_derived(id as u64);
    let pure = match d.kind {
        DerivedKind::NativeFn { .. } => true,
        DerivedKind::Fork => is_pure_native(d.f) && is_pure_native(d.g) && is_pure_native(d.h),
        DerivedKind::Atop => is_pure_native(d.g) && is_pure_native(d.h),
        DerivedKind::Md1D => {
            native_md_idx(d.g).is_some_and(|i| matches!(i, 44..=48 | 50..=52)) && is_pure_native(d.f)
        }
        DerivedKind::Md2D => {
            native_md_idx(d.g).is_some_and(|i| matches!(i, 53..=56))
                && is_pure_native(d.f)
                && is_pure_native(d.h)
        }
        _ => false,
    };
    SCALAR_OP.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() <= id {
            t.resize(id + 1, 0xFF);
        }
        if t[id] == 0xFF {
            t[id] = if pure { PURE_YES } else { PURE_NO };
        }
    });
    pure
}

fn native_md_idx(m: B) -> Option<usize> {
    if !m.is_md() {
        return None;
    }
    match get_derived((m.0 & 0xFFFFFFFFFFFF) >> 3).kind {
        DerivedKind::NativeMd1 { prim_idx } | DerivedKind::NativeMd2 { prim_idx } => Some(prim_idx),
        _ => None,
    }
}

/// True when array `r` could hold a handle of one of the arguments: boxed
/// data (elements) or an array fill. Numeric and character results cannot.
fn may_hold_handles(r: B) -> bool {
    if !rbqn_core::arrstore::is_host_handle(r) {
        return false;
    }
    match rbqn_core::get_arr(r) {
        Some(a) => matches!(a.data, rbqn_core::ArrData::Boxed(_)) || a.fill.is_some_and(|f| f.is_arr()),
        None => true,
    }
}

/// Ends a freshness span on drop (also when the call unwinds).
struct BirthSpan(usize);

impl Drop for BirthSpan {
    fn drop(&mut self) {
        rbqn_core::arrstore::births_release();
    }
}

/// Callee that may keep its arguments: leak them, the result is Borrowed.
#[inline(never)]
fn call_impure(f: B, w: Option<Slot>, x: Slot) -> Slot {
    // An Owned argument holds a strong count. A block callee takes it over (its scope
    // releases it at exit when nothing captured the scope, #161); anyone else leaks it.
    let x_own = matches!(x, Slot::Owned(_));
    let w_own = matches!(w, Some(Slot::Owned(_)));
    let xb = x.leak();
    let wb = w.map(Slot::leak);
    if f.is_fun() {
        let r = if x_own || w_own {
            let owned = [if x_own { xb } else { B::SENTINEL }, if w_own { wb.unwrap_or(B::SENTINEL) } else { B::SENTINEL }];
            call_block_slot(f, wb, xb, &owned)
        } else {
            call_block_slot(f, wb, xb, &[])
        };
        if let Some(r) = r {
            return r;
        }
    }
    if is_native_each(f) {
        // `¨`/`⌜` assemble their result list after the last user call returned: nothing
        // else references it, so the caller owns its count (#161).
        let r = match wb {
            Some(wb) => c2(f, wb, xb),
            None => c1(f, xb),
        };
        if rbqn_core::arrstore::is_host_handle(r) && crate::modifiers::take_assembled(r) {
            // SAFETY: see above; the list's only handle is `r`, its count is ours.
            return Slot::Owned(unsafe { rbqn_core::Val::from_b_owned(r) });
        }
        return Slot::Borrowed(r);
    }
    Slot::Borrowed(match wb {
        Some(wb) => c2(f, wb, xb),
        None => c1(f, xb),
    })
}

/// `f` is `𝔽¨` (or monadic `𝔽⌜`) derived from the native each: its result is the list
/// that `each_c1`/`each_c2` assembled.
fn is_native_each(f: B) -> bool {
    if !f.is_fun() {
        return false;
    }
    let d = get_derived((f.0 & 0xFFFFFFFFFFFF) >> 3);
    d.kind == DerivedKind::Md1D
        && native_md_idx(d.g).is_some_and(|i| i == crate::modifiers::MD1_EACH || i == crate::modifiers::MD1_TBL)
}

/// Calls of user-defined block functions (plain, or derived by a block modifier)
/// whose result keeps its ownership (#161): the body's last value, when it is an
/// `Owned` slot, is the only reference to its array and moves to the caller. Same
/// dispatch as `c1`/`c2`; `None` for any other callee. The arguments are already
/// plain (leaked) handles, so the block may store them.
fn call_block_slot(f: B, w: Option<B>, x: B, owned: &[B]) -> Option<Slot> {
    use crate::vm::exec_block_slot;
    let id = (f.0 & 0xFFFFFFFFFFFF) >> 3;
    let d = get_derived(id);
    let fv = tagu64(id << 3, FUN_TAG);
    match d.kind {
        DerivedKind::FunBlock => {
            let bl = d.bl.as_ref()?;
            let psc = d.sc.as_ref()?.clone();
            Some(match w {
                None => exec_block_slot(bl, &bl.bodies[0], psc, &[f, x, B::SENTINEL], owned),
                Some(w) => {
                    let body = bl.dy_body.as_ref().unwrap_or_else(|| &bl.bodies[0]);
                    exec_block_slot(bl, body, psc, &[f, x, w], owned)
                }
            })
        }
        DerivedKind::Md1D if d.g.is_md1() => {
            let md = get_derived((d.g.0 & 0xFFFFFFFFFFFF) >> 3);
            if md.kind != DerivedKind::Md1Block {
                return None;
            }
            let bl = md.bl.as_ref()?.clone();
            let psc = md.sc.as_ref()?.clone();
            let body = match w {
                None => bl.bodies[0].clone(),
                Some(_) => bl.dy_body.clone().unwrap_or_else(|| bl.bodies[0].clone()),
            };
            Some(exec_block_slot(&bl, &body, psc, &[fv, x, w.unwrap_or(B::SENTINEL), d.g, d.f], owned))
        }
        DerivedKind::Md2D if d.g.is_md2() => {
            let md = get_derived((d.g.0 & 0xFFFFFFFFFFFF) >> 3);
            if md.kind != DerivedKind::Md2Block {
                return None;
            }
            let bl = md.bl.as_ref()?.clone();
            let psc = md.sc.as_ref()?.clone();
            let body = match w {
                None => bl.bodies[0].clone(),
                // NOTE: c2 throws when no dyadic body exists; leave that to it.
                Some(_) => bl.dy_body.clone()?,
            };
            Some(exec_block_slot(&bl, &body, psc, &[fv, x, w.unwrap_or(B::SENTINEL), d.g, d.f, d.h], owned))
        }
        _ => None,
    }
}

/// Call `f` with arguments that may own their arrays; the result's ownership is
/// resolved afterwards:
/// - not pure-native: arguments are leaked (the callee may keep them), result Borrowed;
/// - pure-native, result created during the call: Owned;
/// - result is an Owned argument: that argument's `Val` moves into the result;
/// - otherwise Borrowed, and Owned arguments are dropped, except when a created
///   array could hold their handles (boxed result), in which case they are leaked.
fn call_slots(f: B, w: Option<Slot>, x: Slot) -> Slot {
    use rbqn_core::arrstore::{births_mark, born_since, same_array};
    let (wb, xb) = (w.as_ref().map(Slot::b), x.b());
    // Number arguments to scalar primitives: no arrays anywhere, skip the bookkeeping.
    let op = scalar_op_of(f);
    if op < 18 {
        let scalar = match wb {
            Some(wb) => try_scalar_c2(f, wb, xb),
            None => try_scalar_c1(f, xb),
        };
        if let Some(r) = scalar {
            return Slot::Borrowed(r);
        }
    } else if op == PURE_NO {
        return call_impure(f, w, x);
    }
    if op != PURE_YES && !is_pure_native(f) {
        return call_impure(f, w, x);
    }
    // The arguments stay alive until the call returns; if it unwinds (a BQN error)
    // they are leaked (ManuallyDrop), never freed.
    let w = w.map(std::mem::ManuallyDrop::new);
    let x = std::mem::ManuallyDrop::new(x);
    let span = BirthSpan(births_mark());
    let r = match wb {
        Some(wb) => c2(f, wb, xb),
        None => c1(f, xb),
    };
    let fresh = rbqn_core::arrstore::is_host_handle(r) && born_since(span.0, r);
    // A created array could hold an argument's handle (boxed result). When all it holds
    // are the arguments themselves (`<x`, `w⋈x`) and a fill made during the call, it takes
    // a count of each and the arguments drop normally (#161); otherwise they are leaked.
    let hold = fresh
        && may_hold_handles(r)
        && !rbqn_core::arrstore::adopt_args(
            r,
            |e| [w.as_deref(), Some(&*x)].into_iter().flatten().any(|a| same_array(a.b(), e)),
            |f| born_since(span.0, f),
        );
    drop(span);
    let x = std::mem::ManuallyDrop::into_inner(x);
    let w = w.map(std::mem::ManuallyDrop::into_inner);
    if fresh {
        for arg in [w, Some(x)].into_iter().flatten() {
            if hold {
                arg.leak();
            }
        }
        // SAFETY: `r` was created during this call by a pure-native function, so the
        // only handle copies are the result itself; we take its count.
        return Slot::Owned(unsafe { rbqn_core::Val::from_b_owned(r) });
    }
    let mut result: Option<Slot> = None;
    // The result is an existing array that is no argument itself: an element read out of
    // an argument (`⊑`, `⊏`, ...), or a constant. An owning argument releases its elements
    // when it drops below, so the result takes a count of its own first (#161).
    let aliases_arg = [w.as_ref(), Some(&x)].into_iter().flatten().any(|a| same_array(a.b(), r));
    if !aliases_arg && [w.as_ref(), Some(&x)].into_iter().flatten().any(|a| matches!(a, Slot::Owned(_))) {
        result = Some(Slot::read(r));
    }
    for arg in [w, Some(x)].into_iter().flatten() {
        match arg {
            Slot::Owned(v) if result.is_none() && same_array(v.b(), r) => result = Some(Slot::Owned(v)),
            other => drop(other), // an unreferenced temporary (or a shared count of a variable)
        }
    }
    result.unwrap_or(Slot::Borrowed(r))
}

#[inline(always)]
pub fn c1_slot(f: B, x: Slot) -> Slot {
    if let Slot::Borrowed(xb) = x
        && let Some(r) = try_scalar_c1(f, xb)
    {
        return Slot::Borrowed(r);
    }
    call_slots(f, None, x)
}

#[inline(always)]
pub fn c2_slot(f: B, w: Slot, x: Slot) -> Slot {
    if let (Slot::Borrowed(wb), Slot::Borrowed(xb)) = (&w, &x)
        && let Some(r) = try_scalar_c2(f, *wb, *xb)
    {
        return Slot::Borrowed(r);
    }
    call_slots(f, Some(w), x)
}

pub fn c1(f: B, x: B) -> B {
    if let Some(r) = try_scalar_c1(f, x) { return r; }
    if f.is_fun() {
        let id = (f.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);
        match d.kind {
            DerivedKind::Fork => {
                let hx = c1(d.h, x);
                let fx = c1(d.f, x);
                c2(d.g, fx, hx)
            }
            DerivedKind::Atop => {
                let hx = c1(d.h, x);
                c1(d.g, hx)
            }
            DerivedKind::FunBlock => {
                crate::vm_trace!("c1 FunBlock id={} x={:#x} x_is_arr={} nblocks={}", id, x.0, x.is_arr(), d.bl.as_ref().map_or(0, |b| b.blocks.len()));
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[BLOCK c1] id={} x={}", id, crate::vm::fmt_b_short(x));
                }
                let bl = d.bl.as_ref().unwrap();
                let psc = d.sc.as_ref().unwrap().clone();
                let result = crate::vm::exec_block_with_args(bl, &bl.bodies[0], psc, &[f, x, B::SENTINEL]);
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[BLOCK c1] id={} -> {}", id, crate::vm::fmt_b_short(result));
                }
                result
            }
            DerivedKind::Md1D => {
                let modifier = d.g;
                let operand = d.f;
                if modifier.is_md1() {
                    let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                    let md = get_derived(mid);
                    if md.kind == DerivedKind::Md1Block {
                        crate::vm_trace!("c1 Md1Block mid={} x={:#x}", mid, x.0);
                        let bl = md.bl.as_ref().unwrap().clone();
                        let psc = md.sc.as_ref().unwrap().clone();
                        let body = bl.bodies[0].clone();
                        return crate::vm::exec_block_with_args(
                            &bl, &body, psc.clone(),
                            &[tagu64(id << 3, FUN_TAG), x, B::SENTINEL, modifier, operand],
                        );
                    }
                    if let DerivedKind::NativeMd1 { prim_idx } = &md.kind {
                        crate::vm_trace!("c1 NativeMd1 prim={} x={:#x} x_ia={}", prim_idx, x.0,
                            if x.is_arr() { crate::vm::get_arr(x).map_or(-1i64, |a| a.ia() as i64) } else { -2 });
                        return crate::modifiers::native_md1_c1(*prim_idx, operand, f, x);
                    }
                    if md.kind == DerivedKind::Md2PartialL {
                        let derived_fn = m2_d(md.g, md.f, operand);
                        return c1(derived_fn, x);
                    }
                    if md.kind == DerivedKind::Md2PartialR {
                        let derived_fn = m2_d(md.g, operand, md.h);
                        return c1(derived_fn, x);
                    }
                }
                rbqn_core::error::throw("c1: unhandled md1d dispatch");
            }
            DerivedKind::Md2D => {
                let modifier = d.g;
                let operand_f = d.f;
                let operand_g = d.h;
                if modifier.is_md2() {
                    let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                    let md = get_derived(mid);
                    if md.kind == DerivedKind::Md2Block {
                        let bl = md.bl.as_ref().unwrap().clone();
                        let psc = md.sc.as_ref().unwrap().clone();
                        let body = bl.bodies[0].clone();
                        return crate::vm::exec_block_with_args(
                            &bl, &body, psc.clone(),
                            &[tagu64(id << 3, FUN_TAG), x, B::SENTINEL, modifier, operand_f, operand_g],
                        );
                    }
                    if let DerivedKind::NativeMd2 { prim_idx } = &md.kind {
                        return crate::modifiers::native_md2_c1(*prim_idx, operand_f, operand_g, f, x);
                    }
                }
                rbqn_core::error::throw("c1: unhandled md2d dispatch");
            }
            DerivedKind::NativeFn { prim_idx } => {
                let prims = rbqn_prim::get_runtime();
                let prim = &prims[prim_idx];
                let c1_fn = prim.c1.unwrap_or_else(|| {
                    rbqn_core::error::throw(format!("primitive '{}' has no monadic form", prim.glyph))
                });
                // Shape-only monads on a pending or resident device value: answer
                // from the host-side shape with a data-less stand-in, no readback.
                if matches!(prim.glyph, "≠" | "≢" | "=")
                    && let Some((shape, fill)) = rbqn_core::peek_device(x)
                        .map(|d| (d.shape().to_vec(), d.fill()))
                        .or_else(|| rbqn_core::peek_resident(x).map(|r| (r.shape.clone(), r.fill)))
                {
                    let stand_in = rbqn_core::BqnArr { shape, data: rbqn_core::ArrData::Boxed(vec![]), fill, owns: false };
                    return match c1_fn(x, Some(&stand_in)) {
                        Ok(r) => prim_result_to_b(r),
                        Err(e) => rbqn_core::error::throw_bqn(e),
                    };
                }
                if matches!(prim.glyph, "-" | "÷" | "⌊" | "⌈" | "|")
                    && rbqn_core::peek_resident(x).is_some()
                    && let Some(r) = GPU_RESIDENT_MONAD_HOOK.get().and_then(|h| h(prim.glyph, x))
                {
                    return r;
                }
                let x_arr = crate::vm::get_arr(x);
                crate::vm_trace!(
                    "c1 prim={} x_tag={:#06x} x_ia={}",
                    prim.glyph,
                    (x.0 >> 48) as u16,
                    x_arr.as_ref().map_or(-1i64, |a| a.ia() as i64),
                );
                if crate::vm::prim_trace_enabled() {
                    let glyph = PRIM_GLYPHS.chars().nth(prim_idx).map(|c| c.to_string())
                        .unwrap_or_else(|| prim.glyph.to_string());
                    eprintln!("[PRIM c1] {} x={}", glyph, crate::vm::fmt_b_short(x));
                }
                let result = match c1_fn(x, x_arr.as_deref()) {
                    Ok(r) => r,
                    Err(e) => rbqn_core::error::throw_bqn(e),
                };
                let result_b = prim_result_to_b(result);
                if crate::vm::prim_trace_enabled() {
                    let glyph = PRIM_GLYPHS.chars().nth(prim_idx).map(|c| c.to_string())
                        .unwrap_or_else(|| prim.glyph.to_string());
                    eprintln!("[PRIM c1] {} -> {}", glyph, crate::vm::fmt_b_detail(result_b));
                }
                result_b
            }
            DerivedKind::SysFn { sys_idx } => {
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[SYS c1] sys={} x={}", sys_idx, crate::vm::fmt_b_short(x));
                }
                let result = dispatch_sys_c1(sys_idx, x);
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[SYS c1] sys={} -> {}", sys_idx, crate::vm::fmt_b_detail(result));
                }
                result
            }
            DerivedKind::ScanInv => {
                // Monadic scan inverse (F`⁼ x): undo a scan.
                // result[0] = x[0], result[i] = x[i] F⁼ x[i-1]
                crate::modifiers::scan_inv_c1(d.f, x)
            }
            DerivedKind::LazyInvReg => {
                // Lazy inverse-reg: d.f is the original function, find its inverse and apply
                let inv_fn = inv_reg(d.f);
                c1(inv_fn, x)
            }
            DerivedKind::LazyInvSwap => {
                // Lazy inverse-swap: d.f is the original function, find its swap inverse and apply
                let inv_fn = inv_swap(d.f);
                c1(inv_fn, x)
            }
            DerivedKind::InvBlock => {
                // Block inverse body: execute inv_m_body (monadic 𝕊⁼:) for monadic call.
                // Fall back to inv_x_body (dyadic-inverse monadic half) if inv_m_body absent.
                // NOTE: 𝕊 in the inverse body refers to the FORWARD function (the block itself).
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let inv_body = bl.inv_m_body.clone().or_else(|| bl.inv_x_body.clone());
                if let Some(body) = inv_body {
                    // Reconstruct the forward block function for 𝕊 binding
                    let forward_fn = m_fun_block(bl.clone(), psc.clone());
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_fn, x, B::SENTINEL])
                } else {
                    rbqn_core::error::throw("Block has no monadic inverse header (𝕊⁼:)")
                }
            }
            DerivedKind::InvMd1Block => {
                // 1-modifier block inverse: execute the inverse body of the modifier block.
                // bl = modifier block (with inv_m_body), d.f = operand function.
                // NOTE: 𝕊 in the inverse body refers to the FORWARD derived (not the inverse).
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let operand = d.f;
                let inv_body = bl.inv_m_body.clone().or_else(|| bl.inv_x_body.clone());
                if let Some(body) = inv_body {
                    let modifier_val = make_md1_block_val(&bl, &psc);
                    let forward_derived = m_md1d(modifier_val, operand);
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_derived, x, B::SENTINEL, modifier_val, operand])
                } else {
                    rbqn_core::error::throw("Modifier block has no inverse header (𝔽_𝕣⁼:)")
                }
            }
            DerivedKind::InvMd2Block => {
                // 2-modifier block inverse: execute the inverse body of the modifier block.
                // bl = modifier block, d.f = left operand, d.h = right operand.
                // NOTE: 𝕊 in the inverse body refers to the FORWARD derived function.
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let f_operand = d.f;
                let g_operand = d.h;
                let inv_body = bl.inv_m_body.clone().or_else(|| bl.inv_x_body.clone());
                if let Some(body) = inv_body {
                    let modifier_val = make_md2_block_val(&bl, &psc);
                    let forward_derived = m_md2d(modifier_val, f_operand, g_operand);
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_derived, x, B::SENTINEL, modifier_val, f_operand, g_operand])
                } else {
                    rbqn_core::error::throw("2-modifier block has no inverse header")
                }
            }
            DerivedKind::FfiFn { spec_id } => crate::ffi::ffi_call(spec_id, None, x),
            DerivedKind::PtrFn { ptr_id, op } => crate::ffi::ptr_call(ptr_id, op, None, x),
            _ => rbqn_core::error::throw("c1: unhandled derived kind"),
        }
    } else if f.is_md() {
        rbqn_core::error::throw("Calling a modifier");
    } else {
        f
    }
}

pub fn c2(f: B, w: B, x: B) -> B {
    if let Some(r) = try_scalar_c2(f, w, x) { return r; }
    if f.is_fun() {
        let id = (f.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);
        match d.kind {
            DerivedKind::Fork => {
                let hx = c2(d.h, w, x);
                let fx = c2(d.f, w, x);
                c2(d.g, fx, hx)
            }
            DerivedKind::Atop => {
                let hx = c2(d.h, w, x);
                c1(d.g, hx)
            }
            DerivedKind::FunBlock => {
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[BLOCK c2] id={} w={} x={}", id, crate::vm::fmt_b_short(w), crate::vm::fmt_b_short(x));
                }
                let bl = d.bl.as_ref().unwrap();
                let psc = d.sc.as_ref().unwrap().clone();
                let body = bl.dy_body.as_ref().unwrap_or_else(|| &bl.bodies[0]);
                let result = crate::vm::exec_block_with_args(bl, body, psc, &[f, x, w]);
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[BLOCK c2] id={} -> {}", id, crate::vm::fmt_b_short(result));
                }
                result
            }
            DerivedKind::Md1D => {
                let modifier = d.g;
                let operand = d.f;
                if modifier.is_md1() {
                    let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                    let md = get_derived(mid);
                    if md.kind == DerivedKind::Md1Block {
                        let bl = md.bl.as_ref().unwrap().clone();
                        let psc = md.sc.as_ref().unwrap().clone();
                        let body = bl.dy_body.clone().unwrap_or_else(|| bl.bodies[0].clone());
                        return crate::vm::exec_block_with_args(
                            &bl, &body, psc.clone(),
                            &[tagu64(id << 3, FUN_TAG), x, w, modifier, operand],
                        );
                    }
                    if let DerivedKind::NativeMd1 { prim_idx } = &md.kind {
                        return crate::modifiers::native_md1_c2(*prim_idx, operand, f, w, x);
                    }
                    if md.kind == DerivedKind::Md2PartialL {
                        let derived_fn = m2_d(md.g, md.f, operand);
                        return c2(derived_fn, w, x);
                    }
                    if md.kind == DerivedKind::Md2PartialR {
                        let derived_fn = m2_d(md.g, operand, md.h);
                        return c2(derived_fn, w, x);
                    }
                }
                rbqn_core::error::throw("c2: unhandled md1d dispatch");
            }
            DerivedKind::Md2D => {
                let modifier = d.g;
                let operand_f = d.f;
                let operand_g = d.h;
                if modifier.is_md2() {
                    let mid = (modifier.0 & 0xFFFFFFFFFFFF) >> 3;
                    let md = get_derived(mid);
                    if md.kind == DerivedKind::Md2Block {
                        let bl = md.bl.as_ref().unwrap().clone();
                        let psc = md.sc.as_ref().unwrap().clone();
                        // NOTE: if no dyadic body exists, the derived function cannot be called dyadically
                        let body = if let Some(ref dy) = bl.dy_body {
                            dy.clone()
                        } else {
                            rbqn_core::error::throw("This block cannot be called dyadically");
                        };
                        return crate::vm::exec_block_with_args(
                            &bl, &body, psc.clone(),
                            &[tagu64(id << 3, FUN_TAG), x, w, modifier, operand_f, operand_g],
                        );
                    }
                    if let DerivedKind::NativeMd2 { prim_idx } = &md.kind {
                        return crate::modifiers::native_md2_c2(*prim_idx, operand_f, operand_g, f, w, x);
                    }
                }
                rbqn_core::error::throw("c2: unhandled md2d dispatch");
            }
            DerivedKind::NativeFn { prim_idx } => {
                let prims = rbqn_prim::get_runtime();
                let prim = &prims[prim_idx];
                let c2_fn = prim.c2.unwrap_or_else(|| {
                    rbqn_core::error::throw(format!("primitive '{}' has no dyadic form", prim.glyph))
                });
                // GPU arithmetic sees the raw B so pending device values stay on device.
                if let Some(r) = rbqn_prim::arith_dyad::try_gpu_arith(prim.glyph, w, x) {
                    return r;
                }
                let w_arr = crate::vm::get_arr(w);
                let x_arr = crate::vm::get_arr(x);
                crate::vm_trace!(
                    "c2 prim={} w_tag={:#06x} x_tag={:#06x} x_ia={}",
                    prim.glyph,
                    (w.0 >> 48) as u16,
                    (x.0 >> 48) as u16,
                    x_arr.as_ref().map_or(-1i64, |a| a.ia() as i64),
                );
                if crate::vm::prim_trace_enabled() {
                    let glyph = PRIM_GLYPHS.chars().nth(prim_idx).map(|c| c.to_string())
                        .unwrap_or_else(|| prim.glyph.to_string());
                    eprintln!("[PRIM c2] w={} {} x={} (prim_idx={})",
                        crate::vm::fmt_b_short(w), glyph, crate::vm::fmt_b_short(x), prim_idx);
                }
                let result = match c2_fn(w, w_arr.as_deref(), x, x_arr.as_deref()) {
                    Ok(r) => r,
                    Err(e) => {
                        if crate::vm::prim_trace_enabled() {
                            let trace = crate::vm::vm_trace_dump();
                            eprintln!("=== VM TRACE (last {} ops) ===", trace.len());
                            for t in &trace { eprintln!("  {}", t); }
                        }
                        rbqn_core::error::throw_bqn(e)
                    },
                };
                let result_b = prim_result_to_b(result);
                if crate::vm::prim_trace_enabled() {
                    let glyph = PRIM_GLYPHS.chars().nth(prim_idx).map(|c| c.to_string())
                        .unwrap_or_else(|| prim.glyph.to_string());
                    eprintln!("[PRIM c2] {} -> {}", glyph, crate::vm::fmt_b_detail(result_b));
                }
                result_b
            }
            DerivedKind::SysFn { sys_idx } => {
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[SYS c2] sys={} w={} x={}", sys_idx, crate::vm::fmt_b_short(w), crate::vm::fmt_b_short(x));
                }
                let result = dispatch_sys_c2(sys_idx, w, x);
                if crate::vm::prim_trace_enabled() {
                    eprintln!("[SYS c2] sys={} -> {}", sys_idx, crate::vm::fmt_b_detail(result));
                }
                result
            }
            DerivedKind::ScanInv => {
                // Dyadic scan inverse (w F`⁼ x): undo a scan with initial value w.
                // result[0] = x[0] F⁼ w, result[i] = x[i] F⁼ x[i-1]
                crate::modifiers::scan_inv_c2(d.f, w, x)
            }
            DerivedKind::LazyInvReg => {
                // For dyadic F⁼, the native monadic inverse table is not correct.
                // Fall through to the BQN runtime's inverse resolver which handles
                // dyadic inverses properly (e.g., w+⁼x = x-w, w-⁼x = x+w, etc.).
                let orig = d.f;
                ensure_rt1();
                let reg_fn = INV_REG_FN.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(runtime_inv) = *reg_fn {
                    drop(reg_fn);
                    // Runtime's inv_reg returns a function; call it as c2 wrapper
                    let inv_fn = c1(runtime_inv, orig);
                    c2(inv_fn, w, x)
                } else {
                    drop(reg_fn);
                    // No runtime — fall back to native monadic inverse table (may be wrong for dyadic)
                    let inv_fn = inv_reg(orig);
                    c2(inv_fn, w, x)
                }
            }
            DerivedKind::LazyInvSwap => {
                let inv_fn = inv_swap(d.f);
                c2(inv_fn, w, x)
            }
            DerivedKind::InvBlock => {
                // Block dyadic inverse: prefer inv_w_body (𝕊⁼𝕨:), then inv_x_body.
                // NOTE: inv_m_body is only for monadic calls (𝕊⁼:); don't use it for dyadic.
                // NOTE: 𝕊 refers to the FORWARD function (block itself, not the inverse).
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let inv_body = bl.inv_w_body.clone()
                    .or_else(|| bl.inv_x_body.clone());
                if let Some(body) = inv_body {
                    let forward_fn = m_fun_block(bl.clone(), psc.clone());
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_fn, x, w])
                } else {
                    rbqn_core::error::throw("Block has no dyadic inverse header (𝕊⁼𝕨:)")
                }
            }
            DerivedKind::InvMd1Block => {
                // 1-modifier block inverse dyadic: execute inverse body with w given.
                // Prefer inv_w_body (˜⁼ path), then inv_x_body, then inv_m_body.
                // NOTE: 𝕊 refers to the FORWARD derived (not the inverse).
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let operand = d.f;
                let inv_body = bl.inv_w_body.clone()
                    .or_else(|| bl.inv_x_body.clone())
                    .or_else(|| bl.inv_m_body.clone());
                if let Some(body) = inv_body {
                    let modifier_val = make_md1_block_val(&bl, &psc);
                    let forward_derived = m_md1d(modifier_val, operand);
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_derived, x, w, modifier_val, operand])
                } else {
                    rbqn_core::error::throw("Modifier block has no dyadic inverse header")
                }
            }
            DerivedKind::InvMd2Block => {
                // 2-modifier block inverse dyadic: execute inverse body with w given.
                // NOTE: 𝕊 refers to the FORWARD derived (not the inverse).
                let bl = d.bl.as_ref().unwrap().clone();
                let psc = d.sc.as_ref().unwrap().clone();
                let f_operand = d.f;
                let g_operand = d.h;
                let inv_body = bl.inv_x_body.clone().or_else(|| bl.inv_m_body.clone());
                if let Some(body) = inv_body {
                    let modifier_val = make_md2_block_val(&bl, &psc);
                    let forward_derived = m_md2d(modifier_val, f_operand, g_operand);
                    crate::vm::exec_block_with_args(&bl, &body, psc, &[forward_derived, x, w, modifier_val, f_operand, g_operand])
                } else {
                    rbqn_core::error::throw("2-modifier block has no dyadic inverse header")
                }
            }
            DerivedKind::FfiFn { spec_id } => crate::ffi::ffi_call(spec_id, Some(w), x),
            DerivedKind::PtrFn { ptr_id, op } => crate::ffi::ptr_call(ptr_id, op, Some(w), x),
            _ => rbqn_core::error::throw("c2: unhandled derived kind"),
        }
    } else if f.is_md() {
        rbqn_core::error::throw("Calling a modifier");
    } else {
        f
    }
}

fn prim_result_to_b(r: rbqn_prim::PrimResult) -> B {
    r.leak()
}

/// Unwrap a prim Result, converting errors to BQN panics.
/// Eliminates the repeated `match r { Ok(pr) => prim_result_to_b(pr), Err(e) => throw_bqn(e) }` pattern.
#[inline]
fn call_prim(r: rbqn_core::Result<rbqn_prim::PrimResult>) -> B {
    match r {
        Ok(pr) => prim_result_to_b(pr),
        Err(e) => rbqn_core::error::throw_bqn(e),
    }
}

/// Convert a Rust &str to a BQN character array (B value).
/// Eliminates the repeated `chars: Vec<u32> = s.chars().map... / tag_arr(BqnArr::new_vec_c32(chars))` pattern.
#[inline]
fn str_to_b(s: &str) -> B {
    let chars: Vec<u32> = s.chars().map(|c| c as u32).collect();
    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(chars))
}

/// Reconstruct a Md1Block B value from the block and its parent scope.
/// Used when rebuilding the modifier value for 𝔽 binding in InvMd1Block dispatch.
#[inline]
fn make_md1_block_val(bl: &Arc<Block>, psc: &std::rc::Rc<Scope>) -> B {
    let tmp_id = store_derived(Derived {
        kind: DerivedKind::Md1Block,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl.clone()), sc: Some(psc.clone()),
    });
    tagu64(tmp_id << 3, MD1_TAG)
}

/// Reconstruct a Md2Block B value from the block and its parent scope.
/// Used when rebuilding the modifier value for 𝔽 binding in InvMd2Block dispatch.
#[inline]
fn make_md2_block_val(bl: &Arc<Block>, psc: &std::rc::Rc<Scope>) -> B {
    let tmp_id = store_derived(Derived {
        kind: DerivedKind::Md2Block,
        f: B::SENTINEL, g: B::SENTINEL, h: B::SENTINEL,
        bl: Some(bl.clone()), sc: Some(psc.clone()),
    });
    tagu64(tmp_id << 3, MD2_TAG)
}

/// Convert a primitive index to a NaN-boxed B value.
/// Indices 0-43 are functions, 44-52 are 1-modifiers, 53-63 are 2-modifiers.
pub fn prim_to_b(idx: usize) -> B {
    if idx < 44 {
        m_native_fn(idx)
    } else if idx < 53 {
        m_native_md1(idx)
    } else {
        m_native_md2(idx)
    }
}

/// Dispatch system function c1.
/// System value indices: 0=Type, 1=Decompose, 4=Glyph, 5=PrimInd, 7=Fill,
///   8=setInvReg, 9=setInvSwap, 10=nativeInvReg, 11=nativeInvSwap,
///   22=GroupLen, 23=GroupOrd
fn dispatch_sys_c1(idx: u32, x: B) -> B {
    if idx >= RAND_BASE {
        return rand_call(idx - RAND_BASE, None, x);
    }
    if idx >= HASHMAP_BASE {
        return hashmap_call(idx - HASHMAP_BASE, None, x);
    }
    if idx >= REBQN_BASE {
        return rebqn_call((idx - REBQN_BASE) as usize, x);
    }
    // NOTE: •gpu functions take resident arguments; dispatch them before the
    // get_arr below, which would download one.
    match idx {
        1117 => return gpu_softmax_c1(x),
        1119 => return gpu_tensor_c1(x),
        1124 => return gpu_fetch_c1(x),
        _ => {}
    }
    let x_arr = crate::vm::get_arr(x);
    match idx {
        0 => { // •Type
            call_prim(rbqn_prim::sysfn::type_fn(x, x_arr.as_deref()))
        }
        1 => { // •Decompose
            dispatch_sys_decompose_c1(x)
        }
        4 => { // •Glyph
            dispatch_sys_glyph_c1(x)
        }
        5 => { // •PrimInd — returns primitive index (0..63) or 64 for non-primitives
            dispatch_sys_primind_c1(x)
        }
        7 => { // •Fill / •FillFn
            call_prim(rbqn_prim::sysfn::fill_fn(x, x_arr.as_deref()))
        }
        8 => { // setInvReg: stores x (a BQN function) as the inverse-reg resolver,
               // returns nativeInvReg (sys_idx=10)
            set_inv_reg_fn(x);
            m_sys_fn(10)
        }
        9 => { // setInvSwap: stores x as the inverse-swap resolver,
               // returns nativeInvSwap (sys_idx=11)
            set_inv_swap_fn(x);
            m_sys_fn(11)
        }
        10 => { // nativeInvReg: wraps x so that calling the result computes x's inverse.
            // In CBQN: wraps ALL functions with a lazy inverse resolver.
            // For native primitives with known inverses, return the inverse directly.
            // For everything else, return a wrapper that calls the BQN inverse lookup lazily.
            if x.is_fun() {
                let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
                let d = get_derived(id);
                if let DerivedKind::NativeFn { prim_idx } = d.kind
                    && let Some(inv) = native_inverse_reg(prim_idx) {
                        return inv;
                    }
            }
            // Create a lazy inverse wrapper: a Derived that stores the original function
            // and computes the inverse when called.
            m_lazy_inv_reg(x)
        }
        11 => { // nativeInvSwap: wraps x for swap inverse lookup
            if x.is_fun() {
                let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
                let d = get_derived(id);
                if let DerivedKind::NativeFn { prim_idx } = d.kind
                    && let Some(inv) = native_inverse_swap(prim_idx) {
                        return inv;
                    }
            }
            m_lazy_inv_swap(x)
        }
        22 => { // •_groupLen
            call_prim(rbqn_prim::group::group_len(x, x_arr.as_deref()))
        }
        23 => { // •_groupOrd
            call_prim(rbqn_prim::group::group_ord(x, x_arr.as_deref()))
        }
        // NOTE: •ReBQN
        31 => rebqn_make(x),
        // NOTE: •Out
        32 => {
            // c1: print x (must be a string — char array) to stdout with newline, return x.
            let is_string = crate::vm::get_arr(x)
                .is_some_and(|a| a.rank() == 1 && (0..a.ia()).all(|i| a.get(i).is_ok_and(|b| b.is_c32())));
            if !is_string {
                rbqn_core::error::throw_bqn(rbqn_core::error::BqnError::Domain("•Out 𝕩: 𝕩 must be a string".into()));
            }
            let s = b_to_string(x);
            println!("{}", s);
            x
        }
        // NOTE: •Show
        33 => {
            // c1: format x and print to stdout with newline (as CBQN does), return x.
            let s = format_b_for_show(x);
            println!("{}", s);
            x
        }
        // NOTE: •BQN
        30 => {
            // c1: evaluate BQN source string x, return result.
            let src = b_to_string(x);
            dispatch_sys_bqn_eval(&src)
        }
        // NOTE: •Fmt
        34 => {
            // c1: format x as a BQN value string, return as char array.
            str_to_b(&format_b_for_show(x))
        }
        // NOTE: •Repr
        35 => {
            // c1: return the BQN source representation of x (quoted string for strings, etc.)
            str_to_b(&format_b_repr(x))
        }
        // NOTE: •Exit
        36 => {
            // c1: terminate the process with exit code x (must be a number)
            let code = if x.is_f64() { x.o2f() as i32 } else { 0 };
            std::process::exit(code);
        }
        // NOTE: •args
        37 => {
            // Return command-line arguments as a list of strings
            SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| crate::vm::tag_arr(rbqn_core::array::BqnArr::empty_harr()))
        }
        // NOTE: •path
        38 => {
            // Return the path of the current file, or "" for -e/-p
            SYS_PATH.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| {
                    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(vec![]))
                })
        }
        // NOTE: •name
        39 => {
            // Return the name (basename) of the current file, or "" for -e/-p
            SYS_NAME.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| {
                    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(vec![]))
                })
        }
        // NOTE: •wdpath
        40 => {
            // Return the current working directory as a string
            let wd = std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            str_to_b(&wd)
        }
        // NOTE: •state (placeholder namespace)
        41 => {
            // Return a placeholder — empty namespace-like value
            // For now return SENTINEL (nothing) since full namespace support is deferred
            B::SENTINEL
        }
        100 => { // System value name resolver
            // The compiler calls System(names) to resolve system value names.
            // x is either:
            //   - An empty array: return it unchanged (no system values needed)
            //   - An array of name strings: return an array of B values (functions or values)
            //     each corresponding to the named system value.
            if !x.is_arr() {
                return B::SENTINEL;
            }
            let arr = match crate::vm::get_arr(x) {
                Some(a) => a,
                None => return x,
            };
            if arr.ia() == 0 {
                return x;
            }
            // Each element is a char array (system value name, lowercase)
            let mut results = Vec::with_capacity(arr.ia());
            for i in 0..arr.ia() {
                let name_b = arr.get(i).unwrap_or(B::SENTINEL);
                let name = b_to_string(name_b);
                // Many of these are built once and cached.
                let val = crate::region::unrecorded(|| sys_name_to_b(&name));
                results.push(val);
            }
            crate::vm::b_vec_to_arr(results)
        }
        // NOTE: •file.Lines / •FLines
        50 => file_lines_c1(x),
        // NOTE: •file.List
        51 => file_list_c1(x),
        // NOTE: •FChars — read file as character array
        52 => file_chars_c1(x),
        // NOTE: •FBytes — read file as byte array
        53 => file_bytes_c1(x),
        // NOTE: •file.At — resolve relative path against base
        54 => file_at_c1(x),
        // NOTE: •file.Name — extract filename (basename) from path
        55 => file_name_c1(x),
        // NOTE: •file.Parent — extract parent directory from path
        56 => file_parent_c1(x),
        // NOTE: •file.Exists — check if file exists (returns 0 or 1)
        57 => file_exists_c1(x),
        // NOTE: •file.Type — return file type: 'f', 'd', 'l'
        58 => file_type_c1(x),
        // NOTE: •file.CreateDir — create directory (like mkdir -p)
        59 => file_createdir_c1(x),
        // NOTE: •file.Remove — remove file
        61 => file_remove_c1(x),
        // NOTE: •file.Open — stub (NYI)
        62 => rbqn_core::error::throw("•file.Open: not yet implemented"),
        // NOTE: •file.Chars — same as •FChars via namespace
        63 => file_chars_c1(x),
        // NOTE: •file.Bytes — same as •FBytes via namespace
        64 => file_bytes_c1(x),
        // NOTE: •file.Lines (namespace alias, same as sys 50)
        65 => file_lines_c1(x),
        // NOTE: •Import — load and cache BQN source file
        70 => sys_import_c1(x),
        // NOTE: •ParseFloat — convert BQN string to number
        75 => sys_parsefloat_c1(x),
        // NOTE: •Hash — deterministic hash of value
        76 => sys_hash_c1(x),
        // NOTE: •FromUTF8 — byte array to character array
        78 => sys_fromutf8_c1(x),
        // NOTE: •ToUTF8 — character array to byte array
        79 => sys_toutf8_c1(x),
        // NOTE: •CurrentError — current error in catch context
        80 => {
            if x.is_nsp() {
                rbqn_core::error::throw("•CurrentError: namespace argument reserved for future use");
            }
            match crate::modifiers::get_current_error() {
                Some(msg) => msg,
                None => rbqn_core::error::throw("Not currently within any ⎊"),
            }
        }
        200 => {
            // NOTE: Native repr function used by the BQN formatter.
            // The BQN formatter (f.bqn) takes ⟨Type,Decompose,Glyph,Repr⟩ and uses Repr
            // for atomic values (numbers in ReprAtom). This must be a native Rust function
            // to avoid infinite recursion through the BQN-level Repr.
            native_repr_c1(x)
        }
        201 => { // Internal: /⁼ (inverse of indices)
            call_prim(rbqn_prim::slash::indices_inverse_c1(x, x_arr.as_deref()))
        }
        // NOTE: Internal inverse functions registered in native_inverse_reg
        202 => { // ⋆⁼ = ln(x) — natural logarithm
            call_prim(rbqn_prim::arith_monad::log_c1(x, x_arr.as_deref()))
        }
        203 => { // √⁼ = x^2 — square
            call_prim(rbqn_prim::arith_monad::square_c1(x, x_arr.as_deref()))
        }
        204 => { // +˜⁼ = x÷2 — halve
            call_prim(rbqn_prim::arith_monad::halve_c1(x, x_arr.as_deref()))
        }
        205 => { // ⍉⁼ = inverse transpose (rank≤2: same as ⍉; rank>2: move first axis to last)
            call_prim(rbqn_prim::structural::transpose_inv_c1(x, x_arr.as_deref()))
        }
        206 => { // <⁼ = unbox: extract content from rank-0 array
            if let Some(ref arr) = x_arr {
                if arr.rank() == 0 {
                    arr.get(0).unwrap_or(x)
                } else {
                    rbqn_core::error::throw("<⁼𝕩: 𝕩 must be a rank-0 array")
                }
            } else {
                rbqn_core::error::throw("<⁼𝕩: 𝕩 must be a rank-0 array")
            }
        }
        // NOTE: math sys functions — unique range 1100-1114 to avoid conflicts with sys 100
        1100 => math_sin_c1(x),
        1101 => math_cos_c1(x),
        1102 => math_tan_c1(x),
        1103 => math_asin_c1(x),
        1104 => math_acos_c1(x),
        1105 => math_atan_c1(x),  // monadic: atan(x)
        1106 => math_log_c1(x),   // monadic: ln(x)
        1107 => math_cbrt_c1(x),
        1108 => math_hypot_c1(x), // monadic: |x| (just as fallback)
        1109 => math_erf_c1(x),
        1110 => math_comb_c1(x),  // monadic: treat x as self-comb? use 0 •math.Comb x
        1111 => math_fact_c1(x),
        1112 => math_gcd_c1(x),   // monadic: not well-defined, return x
        1113 => math_lcm_c1(x),   // monadic: not well-defined, return x
        // NOTE: •math.MatMul — monadic: error (requires left argument)
        1114 => rbqn_core::error::throw("•math.MatMul requires left argument (w •math.MatMul x)"),
        // NOTE: issue #133 — •math hyperbolics/ErfC/LogFact/Sum and •file stat functions
        1160 => math_map("Sinh", f64::sinh, x),
        1161 => math_map("Cosh", f64::cosh, x),
        1162 => math_map("Tanh", f64::tanh, x),
        1163 => math_map("Asinh", libm_asinh, x),
        1164 => math_map("Acosh", libm_acosh, x),
        1165 => math_map("Atanh", libm_atanh, x),
        1166 => math_map("ErfC", libm_erfc, x),
        1167 => math_map("LogFact", |v| libm_lgamma(v + 1.0), x),
        1168 => math_sum_c1(x),
        // NOTE: issue #152 — libm-backed Expm1/Log1p/Log2/Log10 (Atan2 is dyadic only)
        1176 => rbqn_core::error::throw("This function can't be called monadically"),
        1177 => math_map("Expm1", libm_expm1, x),
        1178 => math_map("Log1p", libm_log1p, x),
        1179 => math_map("Log2", libm_log2, x),
        1180 => math_map("Log10", libm_log10, x),
        1170 => file_size_c1(x),
        1171 => file_time_c1("Created", x),
        1172 => file_time_c1("Modified", x),
        1173 => file_time_c1("Accessed", x),
        1174 => file_realpath_c1(x),
        1175 => file_mapbytes_c1(x),
        // NOTE: •math.Softmax — monadic: compute softmax of rank-1 numeric array
        1115 => {
            if let Some(hook) = GPU_SOFTMAX_HOOK.get()
                && let Some(result) = hook(x) {
                    return result;
                }
            math_softmax_cpu(x)
        }
        // NOTE: •gpu sys functions — range 1116-1119, 1124 (1117, 1119, 1124 dispatch above)
        1116 => rbqn_core::error::throw("•gpu.MatMul requires left argument (w •gpu.MatMul x)"),
        1118 => B::m_f64(if GPU_AVAILABLE_HOOK.get().is_some_and(|f| f()) { 1.0 } else { 0.0 }),
        // NOTE: •rand sys functions — range 1120-1123
        1121 => rand_range_c1(None, x),
        1122 => rand_deal_c1(None, x),
        1123 => rand_subset_c1(None, x),
        // NOTE: •MakeRand seed — fresh seeded generator namespace
        171 => make_seeded_rand(x),
        // NOTE: •platform.environment — range 1130
        1130 => platform_env_c1(x),
        // NOTE: time functions — sys 140-142
        140 => { // •UnixTime — current epoch seconds
            use std::time::UNIX_EPOCH;
            let secs = std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            B::m_f64(secs)
        }
        141 => { // •MonoTime — monotonic clock in seconds
            static START: std::sync::LazyLock<std::time::Instant> =
                std::sync::LazyLock::new(std::time::Instant::now);
            let secs = START.elapsed().as_secs_f64();
            B::m_f64(secs)
        }
        142 => { // •Delay — sleep for x seconds, return x
            let secs = if x.is_f64() { x.o2f() } else { 0.0 };
            std::thread::sleep(std::time::Duration::from_secs_f64(secs));
            x
        }
        145 => { // •SH — execute shell command, return ⟨exit_code, stdout, stderr⟩
            sh_exec_c1(x)
        }
        // NOTE: •FFI monadic — requires left argument
        160 => rbqn_core::error::throw("•FFI: requires path as left argument (path •FFI spec)"),
        // NOTE: •term.RawMode — enable/disable raw terminal mode
        163 => {
            #[cfg(unix)]
            {
                use std::os::unix::io::AsFd;
                let stdin = std::io::stdin();
                let fd = stdin.as_fd();
                let mut term = nix::sys::termios::tcgetattr(fd)
                    .unwrap_or_else(|_| rbqn_core::error::throw("•term.RawMode: not a terminal"));
                if x.o2f() == 1.0 {
                    term.local_flags.remove(
                        nix::sys::termios::LocalFlags::ICANON | nix::sys::termios::LocalFlags::ECHO
                    );
                } else {
                    term.local_flags.insert(
                        nix::sys::termios::LocalFlags::ICANON | nix::sys::termios::LocalFlags::ECHO
                    );
                }
                nix::sys::termios::tcsetattr(fd, nix::sys::termios::SetArg::TCSAFLUSH, &term)
                    .unwrap_or_else(|_| rbqn_core::error::throw("•term.RawMode: tcsetattr failed"));
                x
            }
            #[cfg(not(unix))]
            rbqn_core::error::throw("•term.RawMode: not available on this platform")
        }
        // NOTE: •term.CharB — blocking character read from stdin
        164 => {
            use std::io::Read;
            let mut buf = [0u8; 1];
            match std::io::stdin().read(&mut buf) {
                Ok(1) => B::m_c32(buf[0] as u32),
                _ => B::m_c32(0), // EOF → @ (NUL char)
            }
        }
        // NOTE: •term.Flush — flush stdout and stderr, return x
        165 => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            x
        }
        // NOTE: •term.CharN — non-blocking character read from stdin
        166 => {
            #[cfg(unix)]
            {
                use std::os::unix::io::AsRawFd;
                use nix::fcntl::{fcntl, FcntlArg, OFlag};
                let fd = std::io::stdin().as_raw_fd();
                let old_flags = fcntl(fd, FcntlArg::F_GETFL).unwrap_or(0);
                let _ = fcntl(fd, FcntlArg::F_SETFL(OFlag::from_bits_truncate(old_flags) | OFlag::O_NONBLOCK));
                use std::io::Read;
                let mut buf = [0u8; 1];
                let result = match std::io::stdin().read(&mut buf) {
                    Ok(1) => B::m_c32(buf[0] as u32),
                    _ => B::m_c32(0), // no data or EOF → @
                };
                let _ = fcntl(fd, FcntlArg::F_SETFL(OFlag::from_bits_truncate(old_flags)));
                result
            }
            #[cfg(not(unix))]
            rbqn_core::error::throw("•term.CharN: not available on this platform")
        }
        // NOTE: •term.OutRaw — write raw bytes to stdout, return x
        167 => {
            use std::io::Write;
            if let Some(arr) = crate::vm::get_arr(x) {
                let bytes: Vec<u8> = (0..arr.ia()).map(|i| {
                    arr.get(i).unwrap_or_else(|e| rbqn_core::error::throw_bqn(e)).o2f() as u8
                }).collect();
                std::io::stdout().write_all(&bytes)
                    .unwrap_or_else(|_| rbqn_core::error::throw("•term.OutRaw: write failed"));
            } else {
                rbqn_core::error::throw("•term.OutRaw: 𝕩 must be a list");
            }
            x
        }
        // NOTE: •term.ErrRaw — write raw bytes to stderr, return x
        168 => {
            use std::io::Write;
            if let Some(arr) = crate::vm::get_arr(x) {
                let bytes: Vec<u8> = (0..arr.ia()).map(|i| {
                    arr.get(i).unwrap_or_else(|e| rbqn_core::error::throw_bqn(e)).o2f() as u8
                }).collect();
                std::io::stderr().write_all(&bytes)
                    .unwrap_or_else(|_| rbqn_core::error::throw("•term.ErrRaw: write failed"));
            } else {
                rbqn_core::error::throw("•term.ErrRaw: 𝕩 must be a list");
            }
            x
        }
        // NOTE: •bit operations are now 1-modifiers (native_md1 idx 70-78), no sys_fn dispatch needed
        // NOTE: •HashMap is dyadic only, as in CBQN
        170 => rbqn_core::error::throw("This function can't be called monadically"),
        // NOTE: •ns.Keys — return exported field names of a namespace
        180 => ns_keys_c1(x),
        // NOTE: •ns.Values — return exported field values of a namespace
        181 => ns_values_c1(x),
        // NOTE: •ns.Has — monadic: 𝕩 is ⟨ns, name⟩ pair → returns 0 or 1
        182 => ns_monadic_err(x),
        // NOTE: •ns.Get — monadic: 𝕩 is ⟨ns, name⟩ pair → returns value
        183 => ns_monadic_err(x),
        _ => rbqn_core::error::throw(format!("system value {idx} not yet implemented (c1)")),
    }
}

/// Dispatch system function c2.
fn dispatch_sys_c2(idx: u32, w: B, x: B) -> B {
    if idx >= RAND_BASE {
        return rand_call(idx - RAND_BASE, Some(w), x);
    }
    if idx >= HASHMAP_BASE {
        return hashmap_call(idx - HASHMAP_BASE, Some(w), x);
    }
    if idx >= REBQN_BASE {
        return rebqn_call((idx - REBQN_BASE) as usize, x);
    }
    // NOTE: before get_arr, which would download a resident argument.
    if idx == 1116 {
        return gpu_matmul_c2(w, x);
    }
    let w_arr = crate::vm::get_arr(w);
    let x_arr = crate::vm::get_arr(x);
    match idx {
        5 => { // •PrimInd dyadic: w is max value (unused), just return primind of x
            dispatch_sys_primind_c1(x)
        }
        7 => { // •_fillBy (dyadic)
            // w‿x: fill value is w, array is x. Return x with fill set to w.
            // For now: just return x (fill tracking is a future enhancement)
            x
        }
        10 => { // nativeInvReg dyadic: w F⁻¹ x → look up inverse-reg of w, call with w,x
            let inv_fn = inv_reg(w);
            c2(inv_fn, w, x)
        }
        11 => { // nativeInvSwap dyadic: similar for swap inverse
            let inv_fn = inv_swap(w);
            c2(inv_fn, w, x)
        }
        22 => { // •_groupLen dyadic: w is desired length, x is indices
            dispatch_sys_group_len_c2(w, x, x_arr.as_deref())
        }
        23 => { // •_groupOrd dyadic: w is lengths, x is indices
            dispatch_sys_group_ord_c2(w, w_arr.as_deref(), x, x_arr.as_deref())
        }
        // NOTE: •file.Lines dyadic — write array of strings to file
        50 => file_lines_c2(w, x),
        // NOTE: •FChars dyadic / •file.Chars dyadic — write string to file
        52 | 63 => file_chars_c2(w, x),
        // NOTE: •FBytes dyadic / •file.Bytes dyadic — write byte array to file
        53 | 64 => file_bytes_c2(w, x),
        // NOTE: •file.At dyadic — resolve name relative to path
        54 => file_at_c2(w, x),
        // NOTE: •file.Rename dyadic — rename file: old •file.Rename new
        60 => file_rename_c2(w, x),
        // NOTE: •Cmp dyadic — total order comparison: returns ¯1, 0, or 1
        77 => sys_cmp_c2(w, x),
        // NOTE: 𝕨 •Import 𝕩 — load with 𝕨 as •args inside the file (uncached)
        70 => sys_import_with(Some(w), x),
        100 => { // •BQN placeholder — just return SENTINEL for now
            B::SENTINEL
        }
        201 => { // Internal: w /⁼ x (dyadic inverse of indices)
            call_prim(rbqn_prim::slash::indices_inverse_c2(w, w_arr.as_deref(), x, x_arr.as_deref()))
        }
        202 => { // Dyadic ⋆⁼: w⋆⁼x = log_w(x) = ln(x)/ln(w) — apply to each element pair
            // For numeric scalar args:
            fn log_base(base: f64, x: f64) -> f64 {
                if base == std::f64::consts::E { x.ln() }
                else { x.log(base) }
            }
            if w.is_f64() && x.is_f64() {
                let w_f = w.o2f();
                let x_f = x.o2f();
                B::m_f64(log_base(w_f, x_f))
            } else if let (Some(wa), Some(xa)) = (w_arr.as_ref(), x_arr.as_ref()) {
                if wa.ia() == xa.ia() {
                    let mut result = Vec::with_capacity(wa.ia());
                    for i in 0..wa.ia() {
                        let wv = wa.get(i).unwrap_or(B::m_f64(1.0)).o2f();
                        let xv = xa.get(i).unwrap_or(B::m_f64(1.0)).o2f();
                        result.push(B::m_f64(log_base(wv, xv)));
                    }
                    let mut out = rbqn_core::array::BqnArr::new_vec_f64(result.iter().map(|b| b.o2f()).collect());
                    out.shape = xa.shape.clone();
                    crate::vm::tag_arr(rbqn_core::array::squeeze_num(out))
                } else if wa.ia() == 1 {
                    // Scalar w, array x
                    let wv = wa.get(0).unwrap_or(B::m_f64(1.0)).o2f();
                    let mut result = Vec::with_capacity(xa.ia());
                    for i in 0..xa.ia() {
                        let xv = xa.get(i).unwrap_or(B::m_f64(1.0)).o2f();
                        result.push(log_base(wv, xv));
                    }
                    let mut out = rbqn_core::array::BqnArr::new_vec_f64(result);
                    out.shape = xa.shape.clone();
                    crate::vm::tag_arr(rbqn_core::array::squeeze_num(out))
                } else {
                    rbqn_core::error::throw("w⋆⁼x: mismatched array lengths")
                }
            } else if w.is_f64() {
                if let Some(xa) = x_arr.as_ref() {
                    let wv = w.o2f();
                    let mut result = Vec::with_capacity(xa.ia());
                    for i in 0..xa.ia() {
                        let xv = xa.get(i).unwrap_or(B::m_f64(1.0)).o2f();
                        result.push(log_base(wv, xv));
                    }
                    let mut out = rbqn_core::array::BqnArr::new_vec_f64(result);
                    out.shape = xa.shape.clone();
                    crate::vm::tag_arr(rbqn_core::array::squeeze_num(out))
                } else {
                    rbqn_core::error::throw("w⋆⁼x: x must be a number")
                }
            } else {
                rbqn_core::error::throw("w⋆⁼x: w and x must be numbers")
            }
        }
        // NOTE: math dyadic functions
        1105 => { // atan2: w •math.Atan x = atan2(w, x) = angle of point (x, w)
            let w_f = w.o2f();
            let x_f = x.o2f();
            B::m_f64(w_f.atan2(x_f))
        }
        1106 => { // log base: w •math.Log x = log_w(x) = ln(x)/ln(w)
            B::m_f64(x.o2f().log(w.o2f()))
        }
        1108 => { // hypot: w •math.Hypot x
            B::m_f64(w.o2f().hypot(x.o2f()))
        }
        1110 => { // comb: w •math.Comb x = C(w, x) = w choose x
            math_comb_c2(w, x)
        }
        1112 => { // gcd: w •math.GCD x
            math_gcd_c2(w, x)
        }
        1113 => { // lcm: w •math.LCM x
            math_lcm_c2(w, x)
        }
        // NOTE: •math.MatMul — dyadic: w •math.MatMul x = matrix multiply
        1114 => {
            if let Some(hook) = GPU_MATMUL_HOOK.get()
                && let Some(result) = hook(w, x) {
                    return result;
                }
            math_matmul_cpu(w, x)
        }
        // NOTE: •math.Softmax — dyadic: not standard, throw error
        1115 => rbqn_core::error::throw("•math.Softmax takes one argument (•math.Softmax x)"),
        1176 => B::m_f64(libm_atan2(x.o2f(), w.o2f())), // w •math.Atan2 x = atan2(x, w), as CBQN
        1160..=1168 | 1170..=1175 | 1177..=1180 => rbqn_core::error::throw("This function can't be called dyadically"),
        1117 => rbqn_core::error::throw("•gpu.Softmax takes one argument (•gpu.Softmax x)"),
        1118 => rbqn_core::error::throw("•gpu.Available takes one argument (•gpu.Available @)"),
        1119 => rbqn_core::error::throw("•gpu.Tensor takes one argument (•gpu.Tensor x)"),
        1124 => rbqn_core::error::throw("•gpu.Fetch takes one argument (•gpu.Fetch x)"),
        // NOTE: rand dyadic: shape •rand.Range n
        1121 => rand_range_c2(None, w, x),
        1123 => rand_subset_c2(None, w, x),
        // NOTE: •SH dyadic: options •SH args
        145 => sh_exec_c2(w, x),
        // NOTE: w(+˜)⁼x = x - w  (dyadic: +˜ swaps: w +˜ y = y+w, inverse = y = x - w)
        204 => {
            call_prim(rbqn_prim::arith_dyad::sub_c2(x, x_arr.as_deref(), w, w_arr.as_deref()))
        }
        // NOTE: w√⁼x = x^w (dyadic sqrt-inverse = power with args swapped)
        // √⁼ monadic is x^2 (sys 203 c1); dyadic is x raised to the power w.
        203 => {
            call_prim(rbqn_prim::arith_dyad::pow_c2(x, x_arr.as_deref(), w, w_arr.as_deref()))
        }
        205 => { // w⍉⁼x = inverse-permutation(w)⍉x
            // For a bijective permutation p, inv_perm[j] = i where p[i] = j.
            // For partial permutations (p has length < rank(x)), fall back to reorder_c2(w, x).
            let rank = if let Some(ref xa) = x_arr { xa.rank() as usize } else { 0 };
            let perm_len = if let Some(ref wa) = w_arr {
                wa.ia()
            } else if w.is_f64() {
                1
            } else {
                0
            };
            // Only compute inverse if p is a full bijection (length == rank, all values distinct and cover 0..rank)
            let is_full_bijection = perm_len == rank && rank > 0 && w_arr.is_some();
            if is_full_bijection
                && let Some(ref wa) = w_arr
                    && let Ok(perm) = wa.i32_iter() {
                        let mut inv_perm = vec![-1i32; rank];
                        let mut valid = true;
                        for (i, &p) in perm.iter().enumerate() {
                            if p < 0 || p as usize >= rank {
                                valid = false;
                                break;
                            }
                            if inv_perm[p as usize] != -1 {
                                valid = false; // duplicate
                                break;
                            }
                            inv_perm[p as usize] = i as i32;
                        }
                        if valid && inv_perm.iter().all(|&v| v >= 0) {
                            // Build the inverse permutation array and call reorder_c2
                            let inv_arr = rbqn_core::array::BqnArr::new_vec_i32(inv_perm);
                            let inv_b = crate::vm::tag_arr(inv_arr);
                            let inv_b_arr = crate::vm::get_arr(inv_b);
                            return call_prim(rbqn_prim::structural::reorder_c2(inv_b, inv_b_arr.as_deref(), x, x_arr.as_deref()));
                        }
                    }
            // Partial permutation (len(w) < rank(x)): extend to full permutation, then invert.
            // CBQN extension rule: uncovered target positions get remaining source axes in order.
            // Example: p=2‿1 rank=4: full_perm = 2‿1‿0‿3
            let n_partial = if let Some(ref wa) = w_arr { wa.ia() } else { 1 };
            let partial: Vec<i32> = if let Some(ref wa) = w_arr {
                wa.i32_iter().unwrap_or_default()
            } else if w.is_f64() {
                vec![w.to_i32().unwrap_or(0)]
            } else {
                vec![]
            };
            // Compute which target positions are covered by the partial permutation
            let mut covered = vec![false; rank];
            for &p in &partial {
                if p >= 0 && (p as usize) < rank {
                    covered[p as usize] = true;
                }
            }
            // Uncovered target positions in order
            let uncovered: Vec<i32> = (0..rank as i32).filter(|&i| !covered[i as usize]).collect();
            // Full permutation: partial for first n_partial axes, then uncovered for remaining
            let mut full_perm = partial.clone();
            for (i, &uc) in uncovered.iter().enumerate() {
                if n_partial + i < rank {
                    full_perm.push(uc);
                }
            }
            if full_perm.len() == rank {
                // Compute inverse of the full permutation
                let mut inv_perm = vec![-1i32; rank];
                let mut valid = true;
                for (i, &p) in full_perm.iter().enumerate() {
                    if p < 0 || p as usize >= rank || inv_perm[p as usize] != -1 {
                        valid = false; break;
                    }
                    inv_perm[p as usize] = i as i32;
                }
                if valid && inv_perm.iter().all(|&v| v >= 0) {
                    let inv_arr = rbqn_core::array::BqnArr::new_vec_i32(inv_perm);
                    let inv_b = crate::vm::tag_arr(inv_arr);
                    let inv_b_arr = crate::vm::get_arr(inv_b);
                    return call_prim(rbqn_prim::structural::reorder_c2(inv_b, inv_b_arr.as_deref(), x, x_arr.as_deref()));
                }
            }
            rbqn_core::error::throw("⍉⁼: cannot compute inverse for given permutation")
        }
        // NOTE: sys 207 = √˜⁼ dyadic: w(√˜)⁼x = ln(w)/ln(x)
        207 => {
            let wf = w.o2f();
            let xf = x.o2f();
            if xf == 1.0 {
                rbqn_core::error::throw("√˜⁼: x=1 has no finite inverse (log(1)=0)");
            }
            B::m_f64(wf.ln() / xf.ln())
        }
        // NOTE: •FFI dyadic — load library and return callable function
        160 => crate::ffi::ffi_load(w, x),
        // NOTE: •ns.Has dyadic: ns •ns.Has name → 0 or 1
        182 => ns_has_c2(w, x),
        // NOTE: •ns.Get dyadic: ns •ns.Get name → value
        183 => ns_get_c2(w, x),
        // NOTE: •HashMap constructor: keys •HashMap vals
        170 => make_hashmap_instance(w, x),
        _ => rbqn_core::error::throw(format!("system value {idx} not yet implemented (c2)")),
    }
}

fn dispatch_sys_group_len_c2(w: B, _x: B, xa: Option<&rbqn_core::BqnArr>) -> B {
    let arr = xa.unwrap_or_else(|| rbqn_core::error::throw("•GroupLen: 𝕩 must be an array"));
    let indices = arr.i32_iter().unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));
    let n = w.o2i() as usize;
    let mut counts = vec![0i32; n];
    for &g in &indices {
        if g >= 0 && (g as usize) < n {
            counts[g as usize] += 1;
        }
    }
    prim_result_to_b(rbqn_prim::PrimResult::Array(rbqn_core::BqnArr::new_vec_i32(counts)))
}

fn dispatch_sys_group_ord_c2(_w: B, wa: Option<&rbqn_core::BqnArr>, _x: B, xa: Option<&rbqn_core::BqnArr>) -> B {
    let warr = wa.unwrap_or_else(|| rbqn_core::error::throw("•GroupOrd: 𝕨 must be an array"));
    let xarr = xa.unwrap_or_else(|| rbqn_core::error::throw("•GroupOrd: 𝕩 must be an array"));
    let lengths = warr.i32_iter().unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));
    let indices = xarr.i32_iter().unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));
    let n_groups = lengths.len();
    let mut offsets = Vec::with_capacity(n_groups + 1);
    offsets.push(0usize);
    for &l in &lengths {
        offsets.push(offsets.last().unwrap() + l as usize);
    }
    let total = *offsets.last().unwrap();
    let mut result = vec![0i32; total];
    let mut pos = offsets[..n_groups].to_vec();
    for (i, &g) in indices.iter().enumerate() {
        if g >= 0 && (g as usize) < n_groups {
            let gu = g as usize;
            if pos[gu] < offsets[gu + 1] {
                result[pos[gu]] = i as i32;
                pos[gu] += 1;
            }
        }
    }
    prim_result_to_b(rbqn_prim::PrimResult::Array(rbqn_core::BqnArr::new_vec_i32(result)))
}

/// •Decompose: return ⟨kind, value⟩ or ⟨kind, modifier, operands...⟩
fn dispatch_sys_decompose_c1(x: B) -> B {
    use rbqn_core::array::BqnArr;
    if x.is_f64() || x.is_c32() || x.is_arr() {
        // Atoms: ⟨-1, x⟩
        let arr = BqnArr::from_b_vec(vec![B::m_i32(-1), x]);
        crate::vm::tag_arr(arr)
    } else if x.is_fun() {
        let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);
        match d.kind {
            DerivedKind::NativeFn { .. } | DerivedKind::SysFn { .. } => {
                // Primitives/system fns: ⟨0, x⟩
                let arr = BqnArr::from_b_vec(vec![B::m_i32(0), x]);
                crate::vm::tag_arr(arr)
            }
            DerivedKind::FunBlock => {
                // Block functions: ⟨1, x⟩ (CBQN block_decompose returns 1)
                let arr = BqnArr::from_b_vec(vec![B::m_i32(1), x]);
                crate::vm::tag_arr(arr)
            }
            DerivedKind::Md1D => {
                // 1-modifier derived: ⟨4, f_operand, modifier⟩
                // NOTE: CBQN order is ⟨type, f, m1⟩ — operand first, modifier second
                let arr = BqnArr::from_b_vec(vec![B::m_i32(4), d.f, d.g]);
                crate::vm::tag_arr(arr)
            }
            DerivedKind::Md2D => {
                // 2-modifier derived: ⟨5, f_operand, modifier, g_operand⟩
                // NOTE: CBQN order is ⟨type, f, m2, g⟩
                let arr = BqnArr::from_b_vec(vec![B::m_i32(5), d.f, d.g, d.h]);
                crate::vm::tag_arr(arr)
            }
            DerivedKind::Atop => {
                // Train atop: ⟨2, g, h⟩
                let arr = BqnArr::from_b_vec(vec![B::m_i32(2), d.g, d.h]);
                crate::vm::tag_arr(arr)
            }
            DerivedKind::Fork => {
                // Train fork: ⟨3, f, g, h⟩
                let arr = BqnArr::from_b_vec(vec![B::m_i32(3), d.f, d.g, d.h]);
                crate::vm::tag_arr(arr)
            }
            _ => {
                let arr = BqnArr::from_b_vec(vec![B::m_i32(-1), x]);
                crate::vm::tag_arr(arr)
            }
        }
    } else if x.is_md1() || x.is_md2() {
        let arr = BqnArr::from_b_vec(vec![B::m_i32(0), x]);
        crate::vm::tag_arr(arr)
    } else {
        let arr = BqnArr::from_b_vec(vec![B::m_i32(-1), x]);
        crate::vm::tag_arr(arr)
    }
}

/// Extract the runtime primitive index from a B value (fun/md1/md2).
/// Returns Some(prim_idx) for native primitives, None for blocks and derived values.
fn native_prim_idx(x: B) -> Option<usize> {
    if x.is_fun() || x.is_md1() || x.is_md2() {
        let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
        match get_derived(id).kind {
            DerivedKind::NativeFn { prim_idx } => Some(prim_idx),
            DerivedKind::NativeMd1 { prim_idx } => Some(prim_idx),
            DerivedKind::NativeMd2 { prim_idx } => Some(prim_idx),
            _ => None,
        }
    } else {
        None
    }
}

/// Map a SysFn sys_idx to its display name (used by •Glyph for system functions).
fn sys_fn_name(sys_idx: u32) -> &'static str {
    match sys_idx {
        0   => "•Type",
        1   => "•Decompose",
        4   => "•Glyph",
        5   => "•PrimInd",
        7   => "•Fill",
        8   => "•setInvReg",
        9   => "•setInvSwap",
        10  => "•nativeInvReg",
        11  => "•nativeInvSwap",
        22  => "•GroupLen",
        23  => "•GroupOrd",
        30  => "•BQN",
        31  => "•ReBQN",
        32  => "•Out",
        33  => "•Show",
        34  => "•Fmt",
        35  => "•Repr",
        36  => "•Exit",
        // NOTE: CBQN's •file is a namespace instance, so its members print as (file).Name.
        50  => "(file).Lines",
        51  => "(file).List",
        52  => "(file).Chars",
        53  => "(file).Bytes",
        54  => "(file).At",
        55  => "(file).Name",
        56  => "(file).Parent",
        57  => "(file).Exists",
        58  => "(file).Type",
        59  => "(file).CreateDir",
        60  => "(file).Rename",
        61  => "(file).Remove",
        62  => "(file).Open",
        63  => "(file).Chars",
        64  => "(file).Bytes",
        180 => "•ns.Keys",
        181 => "•ns.Values",
        182 => "•ns.Has",
        183 => "•ns.Get",
        1100 => "•math.Sin",
        1101 => "•math.Cos",
        1102 => "•math.Tan",
        1103 => "•math.Asin",
        1104 => "•math.Acos",
        1105 => "•math.Atan",
        1106 => "•math.Log",
        1107 => "•math.Cbrt",
        1108 => "•math.Hypot",
        1109 => "•math.Erf",
        1110 => "•math.Comb",
        1111 => "•math.Fact",
        1112 => "•math.Gcd",
        1113 => "•math.Lcm",
        1114 => "•math.MatMul",
        1115 => "•math.Softmax",
        1160 => "•math.Sinh",
        1161 => "•math.Cosh",
        1162 => "•math.Tanh",
        1163 => "•math.Asinh",
        1164 => "•math.Acosh",
        1165 => "•math.Atanh",
        1176 => "•math.Atan2",
        1177 => "•math.Expm1",
        1178 => "•math.Log1p",
        1179 => "•math.Log2",
        1180 => "•math.Log10",
        1166 => "•math.ErfC",
        1167 => "•math.LogFact",
        1168 => "•math.Sum",
        1170 => "(file).Size",
        1171 => "(file).Created",
        1172 => "(file).Modified",
        1173 => "(file).Accessed",
        1174 => "(file).RealPath",
        1175 => "(file).MapBytes",
        1116 => "•gpu.MatMul",
        1117 => "•gpu.Softmax",
        1118 => "•gpu.Available",
        1119 => "•gpu.Tensor",
        1124 => "•gpu.Fetch",
        1121 => "(rand).Range",
        1122 => "(rand).Deal",
        1123 => "(rand).Subset",
        70  => "•Import",
        75  => "•ParseFloat",
        76  => "•Hash",
        78  => "•FromUTF8",
        79  => "•ToUTF8",
        80  => "•CurrentError",
        100 => "•_sys_",
        140 => "•UnixTime",
        141 => "•MonoTime",
        142 => "•Delay",
        145 => "•SH",
        160 => "•FFI",
        163 => "•term.RawMode",
        164 => "•term.CharB",
        165 => "•term.Flush",
        166 => "•term.CharN",
        167 => "•term.OutRaw",
        168 => "•term.ErrRaw",
        170 => "•HashMap",
        171 => "•MakeRand",
        200 => "•_nativeRepr_",
        // NOTE: •MakeRand generator members print like •rand's, matching CBQN.
        i if i >= RAND_BASE => match (i - RAND_BASE) % 4 {
            RAND_RANGE => "(rand).Range",
            RAND_DEAL => "(rand).Deal",
            _ => "(rand).Subset",
        },
        // NOTE: •ReBQN evaluators display as "(REPL)", matching CBQN.
        i if i >= REBQN_BASE => "(REPL)",
        _   => "(system function)",
    }
}

/// •Glyph: return the glyph character for a primitive, or descriptive string for blocks.
fn dispatch_sys_glyph_c1(x: B) -> B {
    let prims = rbqn_prim::get_runtime();
    if let Some(idx) = native_prim_idx(x)
        && idx < prims.len() {
            // NOTE: Return scalar char (m_c32), not char array (str_to_b).
            // CBQN uses m_c32(glyph_char) for primitives, matching BQN type semantics.
            let glyph_char = prims[idx].glyph.chars().next().unwrap_or('+');
            return B::m_c32(glyph_char as u32);
        }
    // System functions: return the •Name string
    if x.is_fun() {
        let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
        let d = get_derived(id);
        if let DerivedKind::SysFn { sys_idx } = d.kind {
            return str_to_b(sys_fn_name(sys_idx));
        }
    }
    // NOTE: the formatter reaches •Glyph for namespaces; CBQN shows `{a‿b⇐}`.
    // exp_gids is padded with -1 to length 2 (compiler.rs); skip the padding.
    if x.is_nsp() {
        let ns = crate::namespace::get_ns(x);
        let names: Vec<String> = ns.desc.exp_gids.iter().filter(|&&g| g >= 0).map(|&g| crate::namespace::gid2str(g)).collect();
        return str_to_b(&format!("{{{}⇐}}", names.join("‿")));
    }
    // System modifiers: return the dotted name like system functions (#154).
    if x.is_md1() || x.is_md2() {
        let id = (x.0 & 0xFFFFFFFFFFFF) >> 3;
        match get_derived(id).kind {
            DerivedKind::NativeMd1 { prim_idx } if prim_idx == crate::modifiers::MD1_TIMED => return str_to_b("•_timed"),
            DerivedKind::NativeMd2 { prim_idx } if prim_idx == crate::modifiers::MD2_WHILE => return str_to_b("•_while_"),
            DerivedKind::NativeMd2 { prim_idx } if prim_idx == crate::modifiers::MD2_FILL_BY => return str_to_b("•_fillBy_"),
            _ => {}
        }
    }
    // Non-primitive blocks and derived values: return descriptive string matching CBQN
    let desc = if x.is_fun() {
        "(function block)"
    } else if x.is_md1() {
        "(1-modifier block)"
    } else if x.is_md2() {
        "(2-modifier block)"
    } else {
        "(derived function)"
    };
    str_to_b(desc)
}

/// Native repr: format a B value as a BQN source string (char array).
/// Used as the FN argument to the BQN formatter module (f.bqn) to avoid infinite recursion.
/// The BQN formatter calls FN for atomic values in ReprAtom; using the BQN-level •Repr
/// would create a cycle. This native version handles all types directly in Rust.
fn native_repr_c1(x: B) -> B {
    str_to_b(&native_repr_str(x))
}

/// Format a number like CBQN: shortest round-trip digits, positional when the
/// decimal exponent is in -4..15, otherwise `d.ddde<exp>`; `¯` for negatives.
pub fn fmt_f64(v: f64) -> String {
    if v.is_nan() { return "NaN".to_string(); }
    if v.is_infinite() {
        return if v > 0.0 { "∞".to_string() } else { "¯∞".to_string() };
    }
    let abs = v.abs();
    let sci = format!("{:e}", abs);
    let exp: i32 = sci.rsplit_once('e').and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
    let s = if abs == 0.0 || (-4..15).contains(&exp) {
        format!("{}", abs)
    } else {
        sci.replace('-', "¯")
    };
    if v < 0.0 { format!("¯{}", s) } else { s }
}

fn native_repr_str(x: B) -> String {
    if x.is_f64() {
        fmt_f64(x.o2f())
    } else if x.is_c32() {
        let cp = x.0 as u32;
        if cp == 0 {
            "@".to_string()
        } else if let Some(c) = char::from_u32(cp) {
            format!("'{}'", c)
        } else {
            format!("@+{}", cp)
        }
    } else if x.is_arr() {
        if let Some(arr) = crate::vm::get_arr(x) {
            native_repr_arr(&arr)
        } else {
            "⟨⟩".to_string()
        }
    } else if x.q_n() {
        "·".to_string()
    } else {
        "(opaque)".to_string()
    }
}

fn native_repr_arr(arr: &rbqn_core::array::BqnArr) -> String {
    // Rank-1 char array → string literal
    if arr.rank() == 1 && arr.is_char_arr()
        && let Ok(chars) = arr.c32_iter() {
            let s: String = chars.iter().filter_map(|&c| char::from_u32(c)).collect();
            // Escape quotes in string
            let escaped = s.replace('"', "\"\"");
            return format!("\"{}\"", escaped);
        }
    // Rank-1 list of numbers → strand or list
    if arr.rank() == 1 {
        let elems: Vec<String> = (0..arr.ia())
            .map(|i| arr.get(i).map(native_repr_str).unwrap_or("?".to_string()))
            .collect();
        if arr.ia() == 0 {
            return "⟨⟩".to_string();
        }
        // Use strand notation for 2+ element numeric lists
        return elems.join("‿");
    }
    // Higher rank: shape⥊repr_flat
    let shape_str = arr.shape.iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join("‿");
    let flat: Vec<String> = (0..arr.ia())
        .map(|i| arr.get(i).map(native_repr_str).unwrap_or("?".to_string()))
        .collect();
    format!("({}⥊{})", shape_str, flat.join("‿"))
}

/// •PrimInd: return the primitive index (0..63) for a primitive, or 64 for non-primitives.
/// CBQN: primInd_c1 in sysfn.c
fn dispatch_sys_primind_c1(x: B) -> B {
    const RT_LEN: i32 = 64;
    match native_prim_idx(x) {
        Some(idx) => B::m_i32(idx as i32),
        None => B::m_i32(RT_LEN),
    }
}

// --- System value name resolver ---

/// Canonical spellings of every `•` system value that `sys_name_to_b` resolves
/// (without the `•`). Used for REPL Tab completion.
pub const SYS_VALUE_NAMES: &[&str] = &[
    "Type", "Decompose", "Glyph", "PrimInd", "Fill", "BQN", "ReBQN", "primitives", "Out", "Show", "Fmt", "Repr",
    "Exit", "args", "path", "name", "wdpath", "state", "FLines", "FChars", "FBytes", "Import",
    "ParseFloat", "Hash", "FromUTF8", "ToUTF8", "CurrentError", "file", "math", "gpu", "rand",
    "MakeRand", "platform", "UnixTime", "MonoTime", "Delay", "SH", "_while_", "_fillBy_", "FFI",
    "bit", "term", "ns", "HashMap", "_timed",
];

/// Map a system value name (lowercase) to its B value.
/// Returns SENTINEL for unknown names (signals to BQN runtime: value unavailable).
fn sys_name_to_b(name: &str) -> B {
    match name {
        // Basic system values (indices matching CBQN sysfn numbering)
        "type"      => m_sys_fn(0),
        "decompose" => m_sys_fn(1),
        "glyph"     => m_sys_fn(4),
        "primind"   => m_sys_fn(5),
        "fill"      => m_sys_fn(7),
        // Runtime I/O and evaluation (callable functions)
        "bqn"       => m_sys_fn(30),
        "rebqn"     => m_sys_fn(31),
        "primitives" => sys_primitives(),
        "out"       => m_sys_fn(32),
        "show"      => m_sys_fn(33),
        "fmt"       => m_sys_fn(34),
        "repr"      => m_sys_fn(35),
        "exit"      => m_sys_fn(36),
        // Environment values (returned as immediate values, not functions)
        "args"      => dispatch_sys_env(37),
        "path"      => dispatch_sys_env(38),
        "name"      => dispatch_sys_env(39),
        "wdpath"    => dispatch_sys_env(40),
        "state"     => dispatch_sys_env(41),
        // File I/O top-level functions
        "flines"    => m_sys_fn(50),   // •FLines — read file as array of strings
        "fchars"    => m_sys_fn(52),   // •FChars — read file as char array
        "fbytes"    => m_sys_fn(53),   // •FBytes — read file as byte array
        // Import
        "import"    => m_sys_fn(70),   // •Import — load and cache BQN file
        // Utility functions
        "parsefloat"   => m_sys_fn(75), // •ParseFloat — string to number
        "hash"         => m_sys_fn(76), // •Hash — deterministic hash
        "fromutf8"     => m_sys_fn(78), // •FromUTF8 — bytes to chars
        "toutf8"       => m_sys_fn(79), // •ToUTF8 — chars to bytes
        "currenterror" => m_sys_fn(80), // •CurrentError — current error in catch
        // NOTE: •file namespace object (Lines, List, and expanded file ops)
        "file"      => make_file_namespace(),
        // NOTE: •math namespace (trig, log, special functions, constants)
        "math"      => make_math_namespace(),
        // NOTE: •gpu namespace (explicit f32 kernels: MatMul, Softmax, Available)
        "gpu"       => make_gpu_namespace(),
        // NOTE: •rand namespace (PRNG: Range, Deal, Subset)
        "rand"      => make_rand_namespace(),
        "makerand"  => m_sys_fn(171),
        // NOTE: •platform namespace (os, bqn.impl, etc.)
        "platform"  => make_platform_namespace(),
        // NOTE: time functions
        "unixtime"  => m_sys_fn(140),
        "monotime"  => m_sys_fn(141),
        "delay"     => m_sys_fn(142),
        // NOTE: shell execution
        "sh"        => m_sys_fn(145),
        // NOTE: •_while_ 2-modifier (CBQN compiler strips underscores → "while")
        "_timed" | "timed" => m_native_md1(crate::modifiers::MD1_TIMED),
        "_while_" | "while" => m_native_md2(crate::modifiers::MD2_WHILE),
        // NOTE: •_fillBy_ 2-modifier (CBQN compiler strips underscores → "fillby")
        "_fillBy_" | "_fillby_" | "fillby" => m_native_md2(crate::modifiers::MD2_FILL_BY),
        // NOTE: •FFI — throws "not supported" on call
        "ffi"       => m_sys_fn(160),
        // NOTE: •bit namespace — bitwise modifier stubs
        "bit"       => make_bit_namespace(),
        // NOTE: •term namespace — terminal I/O stubs
        "term"      => make_term_namespace(),
        // NOTE: •ns namespace — namespace introspection
        "ns"        => make_ns_namespace(),
        // NOTE: •HashMap constructor
        "hashmap"   => m_sys_fn(170),
        _ => B::SENTINEL,
    }
}

/// Return environment value for the given sys_idx.
/// Used both from sys_name_to_b and from sysv_lookup for immediate env values.
pub fn dispatch_sys_env(idx: u32) -> B {
    match idx {
        37 => { // •args
            SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| crate::vm::tag_arr(rbqn_core::array::BqnArr::empty_harr()))
        }
        38 => { // •path
            SYS_PATH.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(vec![])))
        }
        39 => { // •name
            SYS_NAME.lock().unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(|| crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(vec![])))
        }
        40 => { // •wdpath
            let wd = std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            str_to_b(&wd)
        }
        41 => {
            // •state = ⟨•path, •name, •args⟩
            let path = dispatch_sys_env(38);
            let name = dispatch_sys_env(39);
            let args = dispatch_sys_env(37);
            crate::vm::b_vec_to_arr(vec![path, name, args])
        }
        _ => B::SENTINEL,
    }
}

// --- •file namespace ---

/// Cached •file namespace object. Built once on first access.
static FILE_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// Build the •file namespace with all file operation fields.
fn make_file_namespace() -> B {
    let mut guard = FILE_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    // NOTE: Field order must match the scope values array order exactly.
    // Fields: Lines(50), List(51), Chars(63), Bytes(64), At(54), Name(55),
    //         Parent(56), Exists(57), Type(58), CreateDir(59), Rename(60), Remove(61), Open(62)
    let lines_gid     = str2gid("lines");
    let list_gid      = str2gid("list");
    let chars_gid     = str2gid("chars");
    let bytes_gid     = str2gid("bytes");
    let at_gid        = str2gid("at");
    let name_gid      = str2gid("name");
    let parent_gid    = str2gid("parent");
    let exists_gid    = str2gid("exists");
    let type_gid      = str2gid("type");
    let createdir_gid = str2gid("createdir");
    let rename_gid    = str2gid("rename");
    let remove_gid    = str2gid("remove");
    let open_gid      = str2gid("open");
    let path_gid      = str2gid("path");
    let size_gid      = str2gid("size");
    let created_gid   = str2gid("created");
    let modified_gid  = str2gid("modified");
    let accessed_gid  = str2gid("accessed");
    let realpath_gid  = str2gid("realpath");
    let mapbytes_gid  = str2gid("mapbytes");

    let var_am_i32: i32 = 20;
    let var_am_u16: u16 = 20;
    let exp_gids = vec![
        lines_gid, list_gid, chars_gid, bytes_gid, at_gid, name_gid,
        parent_gid, exists_gid, type_gid, createdir_gid, rename_gid, remove_gid, open_gid,
        path_gid, size_gid, created_gid, modified_gid, accessed_gid, realpath_gid, mapbytes_gid,
    ];

    let desc = Arc::new(NSDesc { var_am: var_am_i32, exp_gids });

    // Create a minimal Body for the Scope constructor
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));

    // Build scope with all system function values (order must match exp_gids)
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(50),  // Lines
            m_sys_fn(51),  // List
            m_sys_fn(63),  // Chars
            m_sys_fn(64),  // Bytes
            m_sys_fn(54),  // At
            m_sys_fn(55),  // Name
            m_sys_fn(56),  // Parent
            m_sys_fn(57),  // Exists
            m_sys_fn(58),  // Type
            m_sys_fn(59),  // CreateDir
            m_sys_fn(60),  // Rename
            m_sys_fn(61),  // Remove
            m_sys_fn(62),  // Open
            dispatch_sys_env(38), // path (= •path)
            m_sys_fn(1170), // Size
            m_sys_fn(1171), // Created
            m_sys_fn(1172), // Modified
            m_sys_fn(1173), // Accessed
            m_sys_fn(1174), // RealPath
            m_sys_fn(1175), // MapBytes
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

/// •file.Lines: read a file and return an array of BQN strings (one per line).
fn file_lines_c1(x: B) -> B {
    let path = b_to_string(x);
    let content = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.Lines: cannot read {path}: {e}"))
    });
    let lines: Vec<B> = content.lines().map(str_to_b).collect();
    crate::vm::b_vec_to_arr(lines)
}

/// •file.Lines dyadic: w •file.Lines x — read file x with encoding/options w.
/// For now just ignores w and reads as UTF-8.
fn file_lines_c2(_w: B, x: B) -> B {
    file_lines_c1(x)
}

/// •file.List: list directory entries and return a sorted array of filename strings.
fn file_list_c1(x: B) -> B {
    let path = b_to_string(x);
    let entries = std::fs::read_dir(&path).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.List: cannot list {path}: {e}"))
    });
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    let bqn_names: Vec<B> = names.iter().map(|name| str_to_b(name)).collect();
    crate::vm::b_vec_to_arr(bqn_names)
}

/// •FChars / •file.Chars: read file as character array.
fn file_chars_c1(x: B) -> B {
    let path = resolve_path(b_to_string(x));
    let content = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•FChars: cannot read {path}: {e}"))
    });
    str_to_b(&content)
}

/// •FChars dyadic / •file.Chars dyadic: write string w to file x.
fn file_chars_c2(w: B, x: B) -> B {
    let path = resolve_path(b_to_string(x));
    let content = b_to_string(w);
    std::fs::write(&path, content).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•FChars: cannot write {path}: {e}"))
    });
    w
}

/// •FBytes / •file.Bytes: read file as byte array (numeric 0-255).
fn file_bytes_c1(x: B) -> B {
    let path = resolve_path(b_to_string(x));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•FBytes: cannot read {path}: {e}"))
    });
    let nums: Vec<f64> = bytes.iter().map(|&b| b as f64).collect();
    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_f64(nums))
}

/// •FBytes dyadic / •file.Bytes dyadic: write byte array w to file x.
fn file_bytes_c2(w: B, x: B) -> B {
    let path = resolve_path(b_to_string(x));
    let bytes = b_to_byte_vec(w);
    std::fs::write(&path, &bytes).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•FBytes: cannot write {path}: {e}"))
    });
    w
}

/// •file.At monadic: returns x unchanged (identity for absolute paths).
fn file_at_c1(x: B) -> B {
    // Monadic: just resolve relative to •path
    str_to_b(&resolve_path(b_to_string(x)))
}

/// •file.At dyadic: resolve name x relative to base path w.
fn file_at_c2(w: B, x: B) -> B {
    let base = b_to_string(w);
    let name = b_to_string(x);
    let result = std::path::Path::new(&base).join(&name);
    str_to_b(&result.to_string_lossy())
}

/// •file.Name: extract filename (basename) from path.
fn file_name_c1(x: B) -> B {
    let path_str = b_to_string(x);
    let name = std::path::Path::new(&path_str)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    str_to_b(name)
}

/// •file.Parent: extract parent directory from path (includes trailing slash).
fn file_parent_c1(x: B) -> B {
    let path_str = b_to_string(x);
    let p = std::path::Path::new(&path_str);
    let parent = p.parent()
        .map(|d| {
            let mut s = d.to_string_lossy().into_owned();
            if !s.is_empty() && !s.ends_with('/') {
                s.push('/');
            }
            s
        })
        .unwrap_or_default();
    str_to_b(&parent)
}

/// •file.Exists: check if file or directory exists. Returns 0 or 1.
fn file_exists_c1(x: B) -> B {
    let path_str = resolve_path(b_to_string(x));
    let exists = std::path::Path::new(&path_str).exists();
    B::m_f64(if exists { 1.0 } else { 0.0 })
}

/// Path argument check shared by the issue-#133 `•file` functions.
fn file_path_arg(name: &str, x: B) -> String {
    let ok = x.is_arr()
        && crate::vm::get_arr(x).is_some_and(|a| {
            a.rank() == 1 && (0..a.ia()).all(|i| a.get(i).is_ok_and(|b| b.is_c32()))
        });
    if !ok {
        rbqn_core::error::throw(format!("•file.{name}: Path must be a list of characters"));
    }
    let p = resolve_path(b_to_string(x));
    // CBQN reports the absolute path in errors, so make it absolute up front.
    let abs = std::env::current_dir().map(|d| d.join(&p)).unwrap_or_else(|_| p.clone().into());
    abs.to_string_lossy().into_owned()
}

/// OS error text without Rust's " (os error N)" suffix, as C's strerror gives it.
fn io_msg(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn file_stat(path: &str) -> std::fs::Metadata {
    std::fs::metadata(path).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("Failed to access file \"{path}\": {}", io_msg(&e)))
    })
}

/// •file.Size: byte size of a file.
fn file_size_c1(x: B) -> B {
    let p = file_path_arg("Size", x);
    B::m_f64(file_stat(&p).len() as f64)
}

/// •file.Created / Modified / Accessed: Unix time in seconds. As in CBQN,
/// "Created" is the status-change time (st_ctime), not the birth time; Windows
/// has no status-change time, so there it is the creation time.
fn file_time_c1(name: &str, x: B) -> B {
    let p = file_path_arg(name, x);
    B::m_f64(stat_time(name, &file_stat(&p)))
}

#[cfg(unix)]
fn stat_time(name: &str, m: &std::fs::Metadata) -> f64 {
    use std::os::unix::fs::MetadataExt;
    let (s, ns) = match name {
        "Created" => (m.ctime(), m.ctime_nsec()),
        "Modified" => (m.mtime(), m.mtime_nsec()),
        _ => (m.atime(), m.atime_nsec()),
    };
    s as f64 + ns as f64 * 1e-9
}

#[cfg(not(unix))]
fn stat_time(name: &str, m: &std::fs::Metadata) -> f64 {
    let t = match name {
        "Created" => m.created(),
        "Modified" => m.modified(),
        _ => m.accessed(),
    };
    match t.map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
        Ok(Ok(d)) => d.as_secs_f64(),
        Ok(Err(e)) => -e.duration().as_secs_f64(),
        Err(e) => rbqn_core::error::throw(format!("{name}: {}", io_msg(&e))),
    }
}

/// •file.RealPath: canonical absolute path.
fn file_realpath_c1(x: B) -> B {
    let p = file_path_arg("RealPath", x);
    match std::fs::canonicalize(&p) {
        Ok(r) => str_to_b(&r.to_string_lossy()),
        Err(e) => rbqn_core::error::throw(format!("Failed to resolve \"{p}\": {}", io_msg(&e))),
    }
}

/// •file.MapBytes: file contents as a byte array (read, not mapped).
fn file_mapbytes_c1(x: B) -> B {
    let p = file_path_arg("MapBytes", x);
    let data = std::fs::File::open(&p)
        .and_then(|mut f| {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut v).map(|_| v)
        })
        .unwrap_or_else(|e| {
            if std::path::Path::new(&p).is_dir() || e.kind() != std::io::ErrorKind::NotFound {
                rbqn_core::error::throw("failed to mmap file")
            }
            rbqn_core::error::throw(format!("Failed to open file: {}", io_msg(&e)))
        });
    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_f64(data.iter().map(|&b| b as f64).collect()))
}

/// •file.Type: return file type as character — 'f' (file), 'd' (dir), 'l' (symlink).
fn file_type_c1(x: B) -> B {
    let path_str = resolve_path(b_to_string(x));
    let p = std::path::Path::new(&path_str);
    let meta = std::fs::symlink_metadata(&path_str).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.Type: cannot stat {path_str}: {e}"))
    });
    let ch = if meta.file_type().is_symlink() {
        'l'
    } else if p.is_dir() {
        'd'
    } else {
        'f'
    };
    B::m_c32(ch as u32)
}

/// •file.CreateDir: create directory including parents (like mkdir -p).
fn file_createdir_c1(x: B) -> B {
    let path_str = resolve_path(b_to_string(x));
    std::fs::create_dir_all(&path_str).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.CreateDir: cannot create {path_str}: {e}"))
    });
    x
}

/// •file.Rename dyadic: rename file w to x.
fn file_rename_c2(w: B, x: B) -> B {
    let old = resolve_path(b_to_string(w));
    let new = resolve_path(b_to_string(x));
    std::fs::rename(&old, &new).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.Rename: cannot rename {old} to {new}: {e}"))
    });
    x
}

/// •file.Remove: remove file.
fn file_remove_c1(x: B) -> B {
    let path_str = resolve_path(b_to_string(x));
    std::fs::remove_file(&path_str).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•file.Remove: cannot remove {path_str}: {e}"))
    });
    x
}

// --- •Import ---

/// •Import: load and cache a BQN source file.
fn sys_import_c1(x: B) -> B {
    sys_import_with(None, x)
}

/// With `args` set (dyadic •Import), the file sees them as •args and the
/// import cache is bypassed, since the result depends on the arguments.
fn sys_import_with(args: Option<B>, x: B) -> B {
    let path_str = b_to_string(x);
    let resolved = resolve_path(path_str);

    // Canonicalize path for cache key
    let canonical = std::fs::canonicalize(&resolved)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| resolved.clone());

    // Check cache first
    if args.is_none() {
        let cache = IMPORT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&cached) = cache.get(&canonical) {
            if cached.0 == B::SENTINEL.0 {
                rbqn_core::error::throw(format!("•Import: circular import detected: {canonical}"));
            }
            return cached;
        }
    }

    // Insert sentinel to detect circular imports
    if args.is_none() {
        let mut cache = IMPORT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(canonical.clone(), B::SENTINEL);
    }

    // Read file contents
    let contents = std::fs::read_to_string(&resolved).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•Import: cannot read {resolved}: {e}"))
    });

    // Set •path and •name for the imported file's context
    let old_path = *SYS_PATH.lock().unwrap_or_else(|e| e.into_inner());
    let old_name = *SYS_NAME.lock().unwrap_or_else(|e| e.into_inner());
    set_sys_path(&resolved);
    let old_args = *SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = args {
        *SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
    }

    // Compile and execute the imported file using •BQN machinery
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_sys_bqn_eval_named(&contents, Some(&resolved))
    }));

    // Restore •path and •name
    *SYS_PATH.lock().unwrap_or_else(|e| e.into_inner()) = old_path;
    *SYS_NAME.lock().unwrap_or_else(|e| e.into_inner()) = old_name;
    *SYS_ARGS.lock().unwrap_or_else(|e| e.into_inner()) = old_args;

    let result = match result {
        Ok(v) => v,
        Err(_) => {
            // Remove sentinel on error so caller can retry
            if args.is_none() {
                IMPORT_CACHE.lock().unwrap_or_else(|e| e.into_inner()).remove(&canonical);
            }
            crate::vm::keep_error_site_for_next_throw();
            rbqn_core::error::throw(format!("•Import: error loading {resolved}"))
        }
    };

    // Cache the result
    if args.is_none() {
        IMPORT_CACHE.lock().unwrap_or_else(|e| e.into_inner()).insert(canonical, result);
    }
    result
}

/// Execute BQN source with a given working path context.
fn dispatch_sys_bqn_eval_named(src: &str, name: Option<&str>) -> B {
    dispatch_sys_bqn_eval_in(src, name)
}

// --- Utility functions ---

/// •ParseFloat: convert BQN string to f64.
/// Handles BQN number format: ¯ (minus), ∞ (infinity), π (pi).
fn sys_parsefloat_c1(x: B) -> B {
    let s = b_to_string(x);
    // Pre-process BQN number format
    let normalized: String = s.chars().map(|c| match c {
        '¯' => '-',
        c => c,
    }).collect();
    // Handle special values
    let val: f64 = if normalized == "∞" || normalized == "inf" {
        f64::INFINITY
    } else if normalized == "-∞" || normalized == "-inf" {
        f64::NEG_INFINITY
    } else if normalized == "π" {
        std::f64::consts::PI
    } else if normalized == "-π" {
        -std::f64::consts::PI
    } else {
        // Replace ∞ and π occurrences in mixed expressions
        let s2 = normalized
            .replace('∞', "inf")
            .replace('π', "3.141592653589793");
        s2.parse::<f64>().unwrap_or_else(|_| {
            rbqn_core::error::throw(format!("•ParseFloat: cannot parse {:?}", s))
        })
    };
    B::m_f64(val)
}

/// •Hash: compute a deterministic hash of a BQN value. Returns a non-negative f64.
fn sys_hash_c1(x: B) -> B {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    fn hash_b(b: B) -> u64 {
        rbqn_core::stack::guard();
        let mut h = DefaultHasher::new();
        // NOTE: an array handle is an allocation address (varies per run); hash the tag
        // and the contents instead so •Hash stays deterministic.
        if b.is_arr() { (b.0 >> 48).hash(&mut h) } else { b.0.hash(&mut h) }
        if b.is_arr()
            && let Some(arr) = crate::vm::get_arr(b) {
                for i in 0..arr.ia() {
                    let elem = arr.get(i).unwrap_or(B::SENTINEL);
                    hash_b(elem).hash(&mut h);
                }
            }
        h.finish()
    }

    // Return as positive f64 (mask off sign bit)
    let hash = hash_b(x);
    let positive = (hash & 0x7FFFFFFFFFFFFFFF) as f64;
    B::m_f64(positive)
}

/// •FromUTF8: convert byte array (numeric values 0-255) to character array.
fn sys_fromutf8_c1(x: B) -> B {
    let bytes = b_to_byte_vec(x);
    let s = String::from_utf8(bytes).unwrap_or_else(|e| {
        rbqn_core::error::throw(format!("•FromUTF8: invalid UTF-8: {e}"))
    });
    str_to_b(&s)
}

/// •ToUTF8: convert character array to UTF-8 byte array.
fn sys_toutf8_c1(x: B) -> B {
    let s = b_to_string(x);
    let bytes: Vec<f64> = s.bytes().map(|b| b as f64).collect();
    crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_f64(bytes))
}

/// •Cmp dyadic: total order comparison. Returns ¯1 (w < x), 0 (w = x), 1 (w > x).
fn sys_cmp_c2(w: B, x: B) -> B {
    B::m_i32(total_order_cmp(w, x))
}

/// Total order comparison for BQN values.
/// Type order: number(0) < character(1) < array(2) < function(3) < md1(4) < md2(5) < namespace(6)
fn total_order_cmp(a: B, b: B) -> i32 {
    rbqn_core::stack::guard();
    let type_a = bqn_type_ord(a);
    let type_b = bqn_type_ord(b);
    if type_a != type_b {
        return if type_a < type_b { -1 } else { 1 };
    }
    // Same type — compare by value
    match type_a {
        0 => { // numbers
            let fa = a.o2f();
            let fb = b.o2f();
            if fa < fb { -1 } else if fa > fb { 1 } else { 0 }
        }
        1 => { // characters
            let ca = a.0 as u32;
            let cb = b.0 as u32;
            if ca < cb { -1 } else if ca > cb { 1 } else { 0 }
        }
        2 => { // arrays — lexicographic comparison
            let aa = crate::vm::get_arr(a);
            let ab = crate::vm::get_arr(b);
            match (aa, ab) {
                (Some(arr_a), Some(arr_b)) => {
                    let len = arr_a.ia().min(arr_b.ia());
                    for i in 0..len {
                        let ea = arr_a.get(i).unwrap_or(B::SENTINEL);
                        let eb = arr_b.get(i).unwrap_or(B::SENTINEL);
                        let c = total_order_cmp(ea, eb);
                        if c != 0 { return c; }
                    }
                    if arr_a.ia() < arr_b.ia() { -1 }
                    else if arr_a.ia() > arr_b.ia() { 1 }
                    else { 0 }
                }
                _ => 0,
            }
        }
        _ => { // functions/modifiers: compare by raw id
            if a.0 < b.0 { -1 } else if a.0 > b.0 { 1 } else { 0 }
        }
    }
}

/// Map a B value to a type ordinal for total ordering.
fn bqn_type_ord(b: B) -> i32 {
    if b.is_f64() { 0 }
    else if b.is_c32() { 1 }
    else if b.is_arr() { 2 }
    else if b.is_fun() { 3 }
    else if b.is_md1() { 4 }
    else if b.is_md2() { 5 }
    else { 6 } // namespace or other
}

/// Resolve a path: if relative, join with •path directory. Otherwise return as-is.
fn resolve_path(path: String) -> String {
    let p = std::path::Path::new(&path);
    if p.is_absolute() {
        return path;
    }
    // Try to get •path (the script's directory)
    let sys_path = *SYS_PATH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(path_b) = sys_path {
        let path_str = b_to_string(path_b);
        if !path_str.is_empty() {
            // •path is already the directory (trailing slash)
            let joined = std::path::Path::new(&path_str).join(&path);
            return joined.to_string_lossy().into_owned();
        }
    }
    path
}

/// Convert a B array of numeric values to a Vec<u8> (byte values 0-255).
fn b_to_byte_vec(x: B) -> Vec<u8> {
    if let Some(arr) = crate::vm::get_arr(x) {
        (0..arr.ia())
            .filter_map(|i| arr.get(i).ok())
            .map(|b| {
                if b.is_f64() {
                    b.o2f() as u8
                } else if b.is_c32() {
                    b.0 as u8
                } else {
                    0u8
                }
            })
            .collect()
    } else {
        vec![]
    }
}

/// Public wrapper for b_to_string, used by compiler.rs for nameList resolution.
pub fn b_to_string_pub(x: B) -> String {
    b_to_string(x)
}

/// Convert a B value (character array) to a Rust String.
/// Returns empty string if x is not a character array.
fn b_to_string(x: B) -> String {
    if x.is_arr()
        && let Some(arr) = crate::vm::get_arr(x) {
            let chars: String = (0..arr.ia())
                .filter_map(|i| arr.get(i).ok())
                .filter_map(|b| {
                    if b.is_c32() { char::from_u32(b.0 as u32) } else { None }
                })
                .collect();
            return chars;
        }
    String::new()
}

/// Native fast path for •Fmt / •Repr / implicit print on numeric scalars and
/// rank-1 numeric vectors whose values are all integers with |v| < 1e15.
/// Returns None (caller falls through to the BQN formatter) for anything else.
/// Output matches the self-hosted formatter: Fmt `⟨ 1 2 3 ⟩`, Repr `1‿2‿3`
/// (`⟨x⟩` for length 1, `⟨⟩` for empty), `¯` for the minus sign.
pub fn fast_fmt_ints(x: B, repr: bool) -> Option<String> {
    use rbqn_core::array::ArrData;
    use std::fmt::Write;
    const LIM: f64 = 1e15;
    #[inline]
    fn push(s: &mut String, v: i64) {
        if v < 0 {
            s.push('¯');
        }
        let _ = write!(s, "{}", v.unsigned_abs());
    }
    if x.is_num() {
        let v = x.o2f();
        if v.is_nan() || v.abs() >= LIM || v.fract() != 0.0 {
            return None;
        }
        let mut s = String::new();
        push(&mut s, v as i64);
        return Some(s);
    }
    if !x.is_arr() {
        return None;
    }
    let arr = crate::vm::get_arr(x)?;
    if arr.shape.len() != 1 {
        return None;
    }
    let n = arr.shape[0];
    if n == 0 {
        return match arr.data {
            ArrData::Bit(_) | ArrData::I8(_) | ArrData::I16(_) | ArrData::I32(_) | ArrData::F64(_) => {
                Some("⟨⟩".to_string())
            }
            _ => None,
        };
    }
    let mut s = String::with_capacity(n * 8 + 8);
    let one = n == 1;
    let (open, sep, close) = if repr {
        (if one { "⟨" } else { "" }, "‿", if one { "⟩" } else { "" })
    } else {
        ("⟨ ", " ", " ⟩")
    };
    s.push_str(open);
    macro_rules! each {
        ($v:expr, $conv:expr) => {{
            for (i, &e) in $v.iter().take(n).enumerate() {
                if i > 0 {
                    s.push_str(sep);
                }
                push(&mut s, $conv(e));
            }
        }};
    }
    match &arr.data {
        ArrData::Bit(v) => {
            for i in 0..n {
                if i > 0 {
                    s.push_str(sep);
                }
                s.push(if (v[i / 64] >> (i % 64)) & 1 == 1 { '1' } else { '0' });
            }
        }
        ArrData::I8(v) => each!(v, |e: i8| e as i64),
        ArrData::I16(v) => each!(v, |e: i16| e as i64),
        ArrData::I32(v) => each!(v, |e: i32| e as i64),
        ArrData::F64(v) => {
            if !v.iter().take(n).all(|e| e.abs() < LIM && e.fract() == 0.0) {
                return None;
            }
            each!(v, |e: f64| e as i64)
        }
        _ => return None,
    }
    s.push_str(close);
    Some(s)
}

/// Format a B value for •Show/•Fmt — tries the bootstrap formatter first,
/// falls back to the basic debug format.
fn format_b_for_show(x: B) -> String {
    if let Some(s) = fast_fmt_ints(x, false) {
        return s;
    }
    // Try to use the bootstrap formatter (rt.formatter.0) if available
    let fmt_fn = {
        let guard = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(|rt| rt.formatter.map(|(f, _)| f))
    };
    if let Some(fmt) = fmt_fn
        && let Ok(result) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c1(fmt, x)
        })) {
            let s = b_to_string(result);
            if !s.is_empty() {
                return s;
            }
        }
    // Fallback: basic value description
    crate::vm::fmt_b_detail(x)
}

/// Format a B value for •Repr — quoted strings for strings, numbers as-is, etc.
fn format_b_repr(x: B) -> String {
    if let Some(s) = fast_fmt_ints(x, true) {
        return s;
    }
    // Try to use the bootstrap repr function (rt.formatter.1) if available
    let repr_fn = {
        let guard = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(|rt| rt.formatter.map(|(_, r)| r))
    };
    if let Some(repr) = repr_fn
        && let Ok(result) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c1(repr, x)
        })) {
            let s = b_to_string(result);
            if !s.is_empty() {
                return s;
            }
        }
    // Fallback
    format_b_for_show(x)
}

/// Execute a BQN source string using the stored global runtime.
/// This is the implementation of •BQN.
fn dispatch_sys_bqn_eval(src: &str) -> B {
    dispatch_sys_bqn_eval_in(src, None)
}

fn dispatch_sys_bqn_eval_in(src: &str, name: Option<&str>) -> B {
    // Retrieve the global runtime state
    let (compiler, runtime) = {
        let guard = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(rt) => (rt.compiler, rt.runtime.clone()),
            None => rbqn_core::error::throw("•BQN: runtime not initialized"),
        }
    };
    dispatch_sys_bqn_eval_with(compiler, runtime, src, name)
}

/// Compile `src` with an explicit compiler and runtime array, then run it in a fresh scope.
fn dispatch_sys_bqn_eval_with(compiler: B, runtime: Vec<B>, src: &str, name: Option<&str>) -> B {
    let (block, _) = sys_compile(compiler, &runtime, &[], 0.0, src, name);
    let body = block.bodies[0].clone();
    let var_am = body.var_am;
    let root_scope = std::rc::Rc::new(crate::scope::Scope::new(body.clone(), None, var_am, &[]));
    crate::block::eval_fun_block(block, root_scope)
}

/// Run the BQN compiler on `src`. Returns the root block plus the compiler's result
/// (the REPL needs its `bodies` and `tokenInfo` to track variable names).
fn sys_compile(
    compiler: B, runtime: &[B], var_names: &[String], depth: f64, src: &str, name: Option<&str>,
) -> (Arc<Block>, rbqn_core::Val) {
    if compiler.q_n() || compiler.0 == B::SENTINEL.0 {
        rbqn_core::error::throw("•BQN: compiler not available");
    }

    // ⟨bc, objs, blocks, bodies, indices, tokenInfo⟩
    let comp_result =
        crate::vm::compile_call(compiler, runtime, var_names, depth, src, Some(name.unwrap_or("(•BQN)")));

    let comp_arr = match crate::vm::get_arr(comp_result.b()) {
        Some(a) => a,
        None => rbqn_core::error::throw("•BQN: compiler did not return an array"),
    };

    let bc_b = comp_arr.get(0).unwrap_or_else(|_| rbqn_core::error::throw("•BQN: missing bc"));
    let objs_b = comp_arr.get(1).unwrap_or_else(|_| rbqn_core::error::throw("•BQN: missing objs"));
    let blocks_b = comp_arr.get(2).unwrap_or_else(|_| rbqn_core::error::throw("•BQN: missing blocks"));
    let bodies_b = comp_arr.get(3).unwrap_or_else(|_| rbqn_core::error::throw("•BQN: missing bodies"));

    let indices_b = comp_arr.get(4).unwrap_or(B::SENTINEL);
    let token_info_b = comp_arr.get(5).unwrap_or(B::SENTINEL);

    let bc_arr = match crate::vm::get_arr(bc_b) {
        Some(a) => a,
        None => rbqn_core::error::throw("•BQN: bc is not an array"),
    };
    let bc: Vec<i32> = bc_arr.i32_iter().unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));

    let objs: Vec<B> = if let Some(objs_arr) = crate::vm::get_arr(objs_b) {
        (0..objs_arr.ia()).map(|i| objs_arr.get(i).unwrap_or(B::SENTINEL)).collect()
    } else { vec![] };

    let blocks: Vec<B> = if let Some(blocks_arr) = crate::vm::get_arr(blocks_b) {
        (0..blocks_arr.ia()).map(|i| blocks_arr.get(i).unwrap_or(B::SENTINEL)).collect()
    } else { vec![] };

    let bodies: Vec<B> = if let Some(bodies_arr) = crate::vm::get_arr(bodies_b) {
        (0..bodies_arr.ia()).map(|i| bodies_arr.get(i).unwrap_or(B::SENTINEL)).collect()
    } else { vec![] };

    // `compile_all` takes counts of its own.
    let text = |s: &str| {
        rbqn_core::tag_arr_owned(rbqn_core::array::BqnArr::new_vec_c32(s.chars().map(|c| c as u32).collect()))
    };
    let (src_b2, name_b) = (text(src), name.map(text));

    let block = rbqn_vm_compile_all(
        &bc, objs, &blocks, &bodies,
        indices_b, token_info_b, src_b2.b(),
        name_b.as_ref().map_or(B::SENTINEL, |n| n.b()),
    );
    (block, comp_result)
}

/// Wrapper to call rbqn_vm::compiler::compile_all from within derive.rs
/// (avoids needing to import it directly in the module).
#[allow(clippy::too_many_arguments)]
fn rbqn_vm_compile_all(
    bc: &[i32],
    objs: Vec<B>,
    blocks: &[B],
    bodies: &[B],
    indices: B,
    token_info: B,
    src: B,
    fullpath: B,
) -> Arc<crate::block::Block> {
    crate::compiler::compile_all(bc, objs, blocks, bodies, indices, token_info, src, fullpath, None, 0)
}

// =============================================================================
// •ReBQN
// =============================================================================

/// SysFn indices from here up are •ReBQN evaluators; the offset is the REBQN table slot.
const REBQN_BASE: u32 = 1 << 20;

struct ReBqn {
    /// 0 none (fresh scope per call), 1 strict, 2 loose (persistent scope).
    mode: u8,
    compiler: B,
    runtime: Vec<B>,
    var_names: Vec<String>,
    var_values: Vec<B>,
}

// NOTE: thread-local like the namespace store: the interpreter is single-threaded.
std::thread_local! {
    static REBQN: std::cell::RefCell<Vec<ReBqn>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn is_string_b(x: B) -> bool {
    crate::vm::get_arr(x)
        .is_some_and(|a| a.rank() == 1 && (0..a.ia()).all(|i| a.get(i).is_ok_and(|b| b.is_c32())))
}

/// •ReBQN 𝕩: 𝕩 is a namespace with optional `repl` and `primitives`; returns an evaluator.
fn rebqn_make(x: B) -> B {
    if !x.is_nsp() {
        rbqn_core::error::throw("•ReBQN 𝕩: Argument must be a namespace");
    }
    let ns = crate::namespace::get_ns(x);
    let field = |name: &str| ns.get_by_gid(crate::namespace::str2gid(name)).filter(|b| !b.q_n());
    let mode = match field("repl") {
        None => 0,
        Some(r) if is_string_b(r) => match b_to_string(r).as_str() {
            "none" => 0,
            "strict" => 1,
            "loose" => 2,
            _ => rbqn_core::error::throw("•ReBQN 𝕩: Invalid repl value"),
        },
        Some(_) => rbqn_core::error::throw("•ReBQN 𝕩: Invalid repl value"),
    };
    let (mut compiler, mut runtime, compgen) = {
        let guard = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(rt) => (rt.compiler, rt.runtime.clone(), rt.compgen),
            None => rbqn_core::error::throw("•ReBQN: runtime not initialized"),
        }
    };
    if let Some(prim) = field("primitives") {
        let pairs = match crate::vm::get_arr(prim) {
            Some(a) if a.rank() == 1 => a,
            _ => rbqn_core::error::throw("•ReBQN: 𝕩.primitives must be a list"),
        };
        // Glyph and value per kind: 0 functions, 1 1-modifiers, 2 2-modifiers.
        let mut glyphs: [Vec<u32>; 3] = [vec![], vec![], vec![]];
        let mut values: [Vec<B>; 3] = [vec![], vec![], vec![]];
        for i in 0..pairs.ia() {
            let p = pairs.get(i).unwrap_or(B::SENTINEL);
            let pa = match crate::vm::get_arr(p) {
                Some(a) if a.rank() == 1 && a.ia() == 2 => a,
                _ => rbqn_core::error::throw("•ReBQN: 𝕩.primitives must consist of glyph-primitive pairs"),
            };
            let g = pa.get(0).unwrap_or(B::SENTINEL);
            if !g.is_c32() {
                rbqn_core::error::throw("•ReBQN 𝕩.primitives: Glyphs must be characters");
            }
            let v = pa.get(1).unwrap_or(B::SENTINEL);
            let t = if v.is_fun() { 0 } else if v.is_md1() { 1 } else if v.is_md2() { 2 } else {
                rbqn_core::error::throw("•ReBQN 𝕩.primitives: Primitives must be operations")
            };
            glyphs[t].push(g.o2c().unwrap_or(0));
            values[t].push(v);
        }
        if compgen.q_n() || compgen.0 == B::SENTINEL.0 {
            rbqn_core::error::throw("•ReBQN: compiler generator not available");
        }
        let triple: Vec<B> = glyphs.into_iter()
            .map(|g| crate::vm::tag_arr(rbqn_core::array::BqnArr::new_vec_c32(g)))
            .collect();
        compiler = c1(compgen, crate::vm::tag_arr(rbqn_core::array::BqnArr::from_b_vec(triple)));
        runtime = values.into_iter().flatten().collect();
    }
    let slot = REBQN.with(|t| {
        let mut t = t.borrow_mut();
        t.push(ReBqn { mode, compiler, runtime, var_names: vec![], var_values: vec![] });
        t.len() - 1
    });
    m_sys_fn(REBQN_BASE + slot as u32)
}

/// Run an evaluator made by `rebqn_make` on source string `x`.
fn rebqn_call(slot: usize, x: B) -> B {
    if !is_string_b(x) {
        rbqn_core::error::throw("REPL 𝕩: Argument must be a string");
    }
    let src = b_to_string(x);
    let (mode, compiler, runtime, mut names, values) = REBQN.with(|t| {
        let r = &t.borrow()[slot];
        (r.mode, r.compiler, r.runtime.clone(), r.var_names.clone(), r.var_values.clone())
    });
    if mode == 0 {
        return dispatch_sys_bqn_eval_with(compiler, runtime, &src, Some("(REPL)"));
    }
    // Existing variables are passed to the compiler by name; depth -1 (loose) lets
    // them be redefined, depth 0 (strict) makes redefinition an error.
    let depth = if mode == 2 { -1.0 } else { 0.0 };
    let (block, compiled) = sys_compile(compiler, &runtime, &names, depth, &src, Some("(REPL)"));

    let body = block.bodies[0].clone();
    let var_am = body.var_am;
    let init: Vec<B> = (0..var_am as usize)
        .map(|i| values.get(i).copied().unwrap_or(B::NO_VAR))
        .collect();
    let scope = std::rc::Rc::new(crate::scope::Scope::new(body.clone(), None, var_am, &init));
    let result = crate::vm::eval_bc(&body, scope.clone(), &block);

    // New variables take their names from the compiler's nameList via body 0's varIDs.
    let prev = names.len();
    let part = |i| crate::vm::get_arr(compiled.b()).and_then(|a| a.get(i).ok()).unwrap_or(B::SENTINEL);
    let name_list = repl_name_list(part(5));
    let var_ids = repl_var_ids(part(3));
    for i in prev..var_am as usize {
        let name = match (&name_list, &var_ids) {
            (Some(nl), Some(ids)) if i < ids.len() && ids[i] < nl.len() => nl[ids[i]].clone(),
            _ => format!("_v{}", i),
        };
        names.push(name);
    }
    let new_values: Vec<B> = scope.vars.borrow().iter().take(var_am as usize).copied().collect();
    REBQN.with(|t| {
        let r = &mut t.borrow_mut()[slot];
        r.var_names = names;
        r.var_values = new_values;
    });
    result
}

/// The compiler's variable name list: tokenInfo[2][0].
fn repl_name_list(token_info_b: B) -> Option<Vec<String>> {
    let ti = crate::vm::get_arr(token_info_b)?;
    let ti2 = crate::vm::get_arr(ti.get(2).ok()?)?;
    let nl = crate::vm::get_arr(ti2.get(0).ok()?)?;
    Some((0..nl.ia()).map(|i| nl.get(i).map(b_to_string).unwrap_or_default()).collect())
}

/// varIDs of body 0: bodies[0][2].
fn repl_var_ids(bodies_b: B) -> Option<Vec<usize>> {
    let bodies = crate::vm::get_arr(bodies_b)?;
    let body0 = crate::vm::get_arr(bodies.get(0).ok()?)?;
    if body0.ia() < 3 { return None; }
    let ids = crate::vm::get_arr(body0.get(2).ok()?)?;
    Some((0..ids.ia()).map(|i| ids.get(i).map(|v| v.o2f() as usize).unwrap_or(0)).collect())
}

/// •primitives: ⟨glyph, value⟩ for every runtime primitive, in runtime order.
fn sys_primitives() -> B {
    let runtime = {
        let guard = SYS_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(rt) => rt.runtime.clone(),
            None => vec![],
        }
    };
    let pairs = PRIM_GLYPHS.chars().zip(runtime)
        .map(|(g, v)| crate::vm::b_vec_to_arr(vec![B::m_c32(g as u32), v]))
        .collect();
    crate::vm::b_vec_to_arr(pairs)
}

// =============================================================================
// •math namespace
// =============================================================================

/// Cached •math namespace object.
static MATH_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_math_namespace() -> B {
    let mut guard = MATH_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    // Fields: sin, cos, tan, asin, acos, atan, log, cbrt, hypot, erf, comb, fact, gcd, lcm, pi, matmul, softmax
    let gids = vec![
        str2gid("sin"),    // 0
        str2gid("cos"),    // 1
        str2gid("tan"),    // 2
        str2gid("asin"),   // 3
        str2gid("acos"),   // 4
        str2gid("atan"),   // 5
        str2gid("log"),    // 6
        str2gid("cbrt"),   // 7
        str2gid("hypot"),  // 8
        str2gid("erf"),    // 9
        str2gid("comb"),   // 10
        str2gid("fact"),   // 11
        str2gid("gcd"),    // 12
        str2gid("lcm"),    // 13
        str2gid("pi"),     // 14
        str2gid("matmul"), // 15
        str2gid("softmax"),// 16
        str2gid("sinh"),   // 17
        str2gid("cosh"),   // 18
        str2gid("tanh"),   // 19
        str2gid("asinh"),  // 20
        str2gid("acosh"),  // 21
        str2gid("atanh"),  // 22
        str2gid("erfc"),   // 23
        str2gid("logfact"),// 24
        str2gid("sum"),    // 25
        str2gid("atan2"),  // 26
        str2gid("expm1"),  // 27
        str2gid("log1p"),  // 28
        str2gid("log2"),   // 29
        str2gid("log10"),  // 30
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(1100), // sin
            m_sys_fn(1101), // cos
            m_sys_fn(1102), // tan
            m_sys_fn(1103), // asin
            m_sys_fn(1104), // acos
            m_sys_fn(1105), // atan (mono+dyadic atan2)
            m_sys_fn(1106), // log (mono ln, dyadic log_w)
            m_sys_fn(1107), // cbrt
            m_sys_fn(1108), // hypot (dyadic only, mono falls back)
            m_sys_fn(1109), // erf
            m_sys_fn(1110), // comb
            m_sys_fn(1111), // fact
            m_sys_fn(1112), // gcd
            m_sys_fn(1113), // lcm
            B::m_f64(std::f64::consts::PI), // pi — immediate constant
            m_sys_fn(1114), // matmul
            m_sys_fn(1115), // softmax
            m_sys_fn(1160), // sinh
            m_sys_fn(1161), // cosh
            m_sys_fn(1162), // tanh
            m_sys_fn(1163), // asinh
            m_sys_fn(1164), // acosh
            m_sys_fn(1165), // atanh
            m_sys_fn(1166), // erfc
            m_sys_fn(1167), // logfact
            m_sys_fn(1168), // sum
            m_sys_fn(1176), // atan2
            m_sys_fn(1177), // expm1
            m_sys_fn(1178), // log1p
            m_sys_fn(1179), // log2
            m_sys_fn(1180), // log10
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

// NOTE: Math function helpers — all operate on scalar f64
fn math_scalar(x: B) -> f64 { x.o2f() }

fn math_sin_c1(x: B) -> B  { B::m_f64(math_scalar(x).sin()) }
fn math_cos_c1(x: B) -> B  { B::m_f64(math_scalar(x).cos()) }
fn math_tan_c1(x: B) -> B  { B::m_f64(math_scalar(x).tan()) }
fn math_asin_c1(x: B) -> B { B::m_f64(math_scalar(x).asin()) }
fn math_acos_c1(x: B) -> B { B::m_f64(math_scalar(x).acos()) }
fn math_atan_c1(x: B) -> B { B::m_f64(math_scalar(x).atan()) }
fn math_log_c1(x: B) -> B  { B::m_f64(math_scalar(x).ln()) }
fn math_cbrt_c1(x: B) -> B { B::m_f64(math_scalar(x).cbrt()) }

fn math_hypot_c1(x: B) -> B {
    // Monadic hypot: |x|
    B::m_f64(math_scalar(x).abs())
}

/// Erf approximation (Abramowitz & Stegun, max error ~1.5e-7)
fn erf_approx(x: f64) -> f64 {
    let a1 =  0.254829592_f64;
    let a2 = -0.284496736_f64;
    let a3 =  1.421413741_f64;
    let a4 = -1.453152027_f64;
    let a5 =  1.061405429_f64;
    let p  =  0.3275911_f64;
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + p * x);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
    sign * y
}

// SAFETY: these are the C99 libm prototypes (pure f64 -> f64 by value, no pointers, no
// global state beyond errno), declared once; every call site passes any f64.
unsafe extern "C" {
    #[link_name = "erfc"]
    fn c_erfc(x: f64) -> f64;
    #[link_name = "lgamma"]
    fn c_lgamma(x: f64) -> f64;
    #[link_name = "asinh"]
    fn c_asinh(x: f64) -> f64;
    #[link_name = "acosh"]
    fn c_acosh(x: f64) -> f64;
    #[link_name = "atanh"]
    fn c_atanh(x: f64) -> f64;
    #[link_name = "expm1"]
    fn c_expm1(x: f64) -> f64;
    #[link_name = "log1p"]
    fn c_log1p(x: f64) -> f64;
    #[link_name = "log2"]
    fn c_log2(x: f64) -> f64;
    #[link_name = "log10"]
    fn c_log10(x: f64) -> f64;
    #[link_name = "atan2"]
    fn c_atan2(y: f64, x: f64) -> f64;
}
// NOTE: Rust's own asinh/acosh/atanh differ from C libm by an ulp (e.g. atanh 0.5);
// CBQN calls libm, so call it too.
fn libm_asinh(x: f64) -> f64 {
    // SAFETY: libm `asinh` is a pure function of its f64 argument.
    unsafe { c_asinh(x) }
}
fn libm_acosh(x: f64) -> f64 {
    // SAFETY: libm `acosh` is a pure function of its f64 argument.
    unsafe { c_acosh(x) }
}
fn libm_atanh(x: f64) -> f64 {
    // SAFETY: libm `atanh` is a pure function of its f64 argument.
    unsafe { c_atanh(x) }
}
fn libm_expm1(x: f64) -> f64 {
    // SAFETY: libm `expm1` is a pure function of its f64 argument.
    unsafe { c_expm1(x) }
}
fn libm_log1p(x: f64) -> f64 {
    // SAFETY: libm `log1p` is a pure function of its f64 argument.
    unsafe { c_log1p(x) }
}
fn libm_log2(x: f64) -> f64 {
    // SAFETY: libm `log2` is a pure function of its f64 argument.
    unsafe { c_log2(x) }
}
fn libm_log10(x: f64) -> f64 {
    // SAFETY: libm `log10` is a pure function of its f64 argument.
    unsafe { c_log10(x) }
}
fn libm_atan2(y: f64, x: f64) -> f64 {
    // SAFETY: libm `atan2` is a pure function of its f64 arguments.
    unsafe { c_atan2(y, x) }
}
fn libm_erfc(x: f64) -> f64 {
    // SAFETY: libm `erfc` is a pure function of its f64 argument.
    unsafe { c_erfc(x) }
}
fn libm_lgamma(x: f64) -> f64 {
    // SAFETY: libm `lgamma` only writes the global `signgam`, which nothing here reads.
    unsafe { c_lgamma(x) }
}

/// Apply `f` to every number in `x`, recursing into nested arrays (CBQN's
/// `arith_recm`). Non-numbers throw `•math.<name> 𝕩: 𝕩 contained non-number`.
fn math_map(name: &str, f: fn(f64) -> f64, x: B) -> B {
    if x.is_f64() {
        return B::m_f64(f(x.o2f()));
    }
    let Some(arr) = crate::vm::get_arr(x) else {
        rbqn_core::error::throw(format!("•math.{name} 𝕩: 𝕩 contained non-number"))
    };
    let elems: Vec<B> = (0..arr.ia())
        .map(|i| math_map(name, f, arr.get(i).unwrap_or(B::m_f64(0.0))))
        .collect();
    let mut out = if elems.iter().all(|b| b.is_f64()) {
        rbqn_core::array::squeeze_num(rbqn_core::array::BqnArr::new_vec_f64(elems.iter().map(|b| b.o2f()).collect()))
    } else {
        rbqn_core::array::BqnArr::from_b_vec(elems)
    };
    out.shape = arr.shape.clone();
    crate::vm::tag_arr(out)
}

/// Float sum with CBQN's SIMD association order (`si_sum_f64`, 2 lanes: the
/// x86-64 SSE2 build; matches the reference binary on all probes):
/// the partial tail vector seeds the accumulator, full vectors are added in
/// groups of four combined pairwise, then the lanes are added.
fn simd_sum(v: &[f64]) -> f64 {
    const L: usize = 2;
    let e = v.len() / L;
    let mut r = [0.0f64; L];
    for (k, slot) in r.iter_mut().enumerate().take(v.len() % L) {
        *slot = v[e * L + k];
    }
    let vec = |i: usize| -> [f64; L] { std::array::from_fn(|k| v[i * L + k]) };
    let add = |a: [f64; L], b: [f64; L]| -> [f64; L] { std::array::from_fn(|k| a[k] + b[k]) };
    let f = e / 4;
    for g in 0..f {
        let w = add(add(vec(g * 4), vec(g * 4 + 1)), add(vec(g * 4 + 2), vec(g * 4 + 3)));
        r = add(r, w);
    }
    for i in f * 4..e {
        r = add(r, vec(i));
    }
    r[0] + r[1]
}

/// •math.Sum: `+´` on a list of numbers with pairwise accumulation.
fn math_sum_c1(x: B) -> B {
    let arr = if x.is_arr() { crate::vm::get_arr(x) } else { None };
    let Some(arr) = arr.filter(|a| a.rank() == 1) else {
        let shape = match crate::vm::get_arr(x) {
            Some(a) if a.rank() > 0 => a.shape.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("‿"),
            _ => "⟨⟩".to_string(),
        };
        rbqn_core::error::throw(format!("•math.Sum 𝕩: 𝕩 must be a list ({shape} ≡ ≢𝕩)"))
    };
    let mut vals = Vec::with_capacity(arr.ia());
    for i in 0..arr.ia() {
        let e = arr.get(i).unwrap_or(B::m_f64(0.0));
        if !e.is_f64() {
            rbqn_core::error::throw("•math.Sum 𝕩: 𝕩 elements must be numbers");
        }
        vals.push(e.o2f());
    }
    B::m_f64(simd_sum(&vals))
}

fn math_erf_c1(x: B) -> B { B::m_f64(erf_approx(math_scalar(x))) }

fn math_fact_c1(x: B) -> B {
    let n = math_scalar(x);
    if n < 0.0 {
        return B::m_f64(f64::NAN);
    }
    if n.fract() == 0.0 && n <= 20.0 {
        // Exact integer factorial
        let mut result = 1u64;
        for i in 1..=(n as u64) {
            result = result.saturating_mul(i);
        }
        B::m_f64(result as f64)
    } else {
        // Use Stirling / lgamma approximation: n! = Γ(n+1) = exp(lgamma(n+1))
        B::m_f64(lgamma_approx(n + 1.0).exp())
    }
}

/// Simple lgamma approximation using Lanczos method (g=7, n=9 coefficients)
fn lgamma_approx(x: f64) -> f64 {
    // NOTE: Use Lanczos approximation. Coefficients for g=7.
    const G: f64 = 7.0;
    const COEFFS: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.5203681218851,
        -1259.1392167224028,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507343278686905,
        -0.13857109526572012,
        9.984_369_578_019_572e-6,
        1.5056327351493116e-7,
    ];
    if x < 0.5 {
        std::f64::consts::PI.ln() - ((std::f64::consts::PI * x).sin().ln()) - lgamma_approx(1.0 - x)
    } else {
        let x = x - 1.0;
        let mut a = COEFFS[0];
        for (i, &c) in COEFFS[1..].iter().enumerate() {
            a += c / (x + (i + 1) as f64);
        }
        let t = x + G + 0.5;
        0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
    }
}

fn math_comb_c1(_x: B) -> B {
    rbqn_core::error::throw("This function can't be called monadically")
}

fn math_comb_c2(w: B, x: B) -> B {
    // w •math.Comb x = C(w, x) = w choose x
    let n = w.o2f().round() as i64;
    let k = x.o2f().round() as i64;
    if k < 0 || k > n {
        return B::m_f64(0.0);
    }
    let k = k.min(n - k); // symmetry: C(n,k) = C(n,n-k)
    let mut result = 1.0_f64;
    for i in 0..k {
        result = result * (n - i) as f64 / (i + 1) as f64;
    }
    B::m_f64(result.round())
}

fn math_gcd_c1(_x: B) -> B {
    rbqn_core::error::throw("This function can't be called monadically")
}

fn math_gcd_c2(w: B, x: B) -> B {
    let mut a = w.o2f().round() as i64;
    let mut b = x.o2f().round() as i64;
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    B::m_f64(a as f64)
}

fn math_lcm_c1(_x: B) -> B {
    rbqn_core::error::throw("This function can't be called monadically")
}

fn math_lcm_c2(w: B, x: B) -> B {
    let a = w.o2f().round() as i64;
    let b = x.o2f().round() as i64;
    if a == 0 || b == 0 {
        return B::m_f64(0.0);
    }
    // gcd
    let mut ga = a.abs();
    let mut gb = b.abs();
    while gb != 0 {
        let t = gb;
        gb = ga % gb;
        ga = t;
    }
    let gcd = ga;
    B::m_f64((a.abs() / gcd * b.abs()) as f64)
}

/// Numeric array elements as f64; `what` names the argument in the error.
fn num_arr_f64(arr: &rbqn_core::array::BqnArr, what: &str) -> Vec<f64> {
    match &arr.data {
        rbqn_core::array::ArrData::F64(v) => v.clone(),
        rbqn_core::array::ArrData::I32(v) => v.iter().map(|&x| x as f64).collect(),
        rbqn_core::array::ArrData::I16(v) => v.iter().map(|&x| x as f64).collect(),
        rbqn_core::array::ArrData::I8(v)  => v.iter().map(|&x| x as f64).collect(),
        rbqn_core::array::ArrData::Bit(v) => (0..arr.ia()).map(|i| ((v[i/64] >> (i%64)) & 1) as f64).collect(),
        _ => rbqn_core::error::throw(format!("{what} must be numeric")),
    }
}

/// An f64 result array with fill 0.
fn f64_arr(shape: Vec<usize>, vals: Vec<f64>) -> B {
    crate::vm::tag_arr(rbqn_core::array::BqnArr {
        shape,
        data: rbqn_core::array::ArrData::F64(vals),
        fill: Some(B::m_f64(0.0)),
        owns: false,
    })
}

/// CPU fallback softmax: numerically stable via max subtraction.
fn math_softmax_cpu(x: B) -> B {
    let arr = crate::vm::get_arr(x).unwrap_or_else(|| rbqn_core::error::throw("•math.Softmax: argument must be a numeric array"));
    if arr.rank() != 1 {
        rbqn_core::error::throw("•math.Softmax: argument must be rank-1");
    }
    let n = arr.ia();
    let vals = num_arr_f64(&arr, "•math.Softmax: argument");
    // Numerical stability: subtract max before exp
    let max = vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = vals.iter().map(|&v| (v - max).exp()).collect();
    let sum: f64 = exps.iter().sum();
    let probs: Vec<f64> = exps.iter().map(|&e| e / sum).collect();
    f64_arr(vec![n], probs)
}

/// A numeric array as a matmul operand: typed slices are packed without an f64 copy
/// (bit arrays are the one case that widens first, into `tmp`).
fn mat_operand<'a>(arr: &'a rbqn_core::array::BqnArr, tmp: &'a mut Vec<f64>, what: &str) -> rbqn_prim::matmul::Mat<'a> {
    use rbqn_core::array::ArrData;
    use rbqn_prim::matmul::Mat;
    match &arr.data {
        ArrData::F64(v) => Mat::F64(v),
        ArrData::I32(v) => Mat::I32(v),
        ArrData::I16(v) => Mat::I16(v),
        ArrData::I8(v) => Mat::I8(v),
        _ => {
            *tmp = num_arr_f64(arr, what);
            Mat::F64(tmp)
        }
    }
}

/// CPU matmul for rank-2 arrays: the blocked parallel kernel (issue #166).
/// Also the target of the `+˝∘×⎉1‿∞` idiom.
pub fn math_matmul_cpu(w: B, x: B) -> B {
    matmul_checked(w, x, "•math.MatMul", false)
}

fn matmul_checked(w: B, x: B, name: &str, seed_first: bool) -> B {
    let wa = crate::vm::get_arr(w).unwrap_or_else(|| rbqn_core::error::throw(format!("{name}: left argument must be a rank-2 array")));
    let xa = crate::vm::get_arr(x).unwrap_or_else(|| rbqn_core::error::throw(format!("{name}: right argument must be a rank-2 array")));
    if wa.rank() != 2 { rbqn_core::error::throw(format!("{name}: left argument must be rank-2")); }
    if xa.rank() != 2 { rbqn_core::error::throw(format!("{name}: right argument must be rank-2")); }
    let (m, k, kx, n) = (wa.shape[0], wa.shape[1], xa.shape[0], xa.shape[1]);
    if k != kx {
        rbqn_core::error::throw(format!("{name}: inner dimensions must match: {}≠{}", k, kx));
    }
    let (mut t1, mut t2) = (Vec::new(), Vec::new());
    let wm = mat_operand(&wa, &mut t1, &format!("{name}: left argument"));
    let xm = mat_operand(&xa, &mut t2, &format!("{name}: right argument"));
    f64_arr(vec![m, n], rbqn_prim::matmul::matmul(wm, xm, m, k, n, seed_first))
}

/// `w +˝∘×⎉1‿∞ x` for non-empty rank-2 numeric `w` and `x` with matching inner length:
/// the same blocked parallel kernel as `•math.MatMul` (issue #166). `f` and `g` are the
/// operands of `⎉` (`+˝∘×` and `1‿∞`); None when the pattern or the arguments do not fit, and
/// the generic rank path runs. The sum starts from the first product like `+˝`, and the
/// result is squeezed like the generic path's arithmetic result.
pub fn matmul_idiom(f: B, g: B, w: B, x: B) -> Option<B> {
    use rbqn_core::array::ArrData;
    // g = 1‿∞
    if !g.is_arr() { return None; }
    let ga = crate::vm::get_arr(g)?;
    let spec = match &ga.data { ArrData::F64(v) => v.clone(), ArrData::I32(v) => v.iter().map(|&e| e as f64).collect(), ArrData::I16(v) => v.iter().map(|&e| e as f64).collect(), ArrData::I8(v) => v.iter().map(|&e| e as f64).collect(), _ => return None };
    if spec.as_slice() != [1.0, f64::INFINITY] { return None; }
    // f = (+˝)∘×
    let md2d = |v: B| -> Option<std::rc::Rc<Derived>> {
        if !v.is_fun() { return None; }
        let d = get_derived((v.0 & 0xFFFFFFFFFFFF) >> 3);
        (d.kind == DerivedKind::Md2D).then_some(d)
    };
    let atop = md2d(f)?;
    if native_md_idx(atop.g) != Some(53) || native_prim_idx(atop.h) != Some(2) { return None; }
    if !atop.f.is_fun() { return None; }
    let fold = get_derived((atop.f.0 & 0xFFFFFFFFFFFF) >> 3);
    if fold.kind != DerivedKind::Md1D || native_md_idx(fold.g) != Some(51) || native_prim_idx(fold.f) != Some(0) { return None; }
    let (wa, xa) = (crate::vm::get_arr(w)?, crate::vm::get_arr(x)?);
    if wa.rank() != 2 || xa.rank() != 2 { return None; }
    let (m, k, kx, n) = (wa.shape[0], wa.shape[1], xa.shape[0], xa.shape[1]);
    if k != kx || m == 0 || k == 0 || n == 0 { return None; }
    let numeric = |a: &rbqn_core::array::BqnArr| matches!(a.data, ArrData::F64(_) | ArrData::I32(_) | ArrData::I16(_) | ArrData::I8(_) | ArrData::Bit(_));
    if !numeric(&wa) || !numeric(&xa) { return None; }
    let (mut t1, mut t2) = (Vec::new(), Vec::new());
    let wm = mat_operand(&wa, &mut t1, "");
    let xm = mat_operand(&xa, &mut t2, "");
    let vals = rbqn_prim::matmul::matmul(wm, xm, m, k, n, true);
    let out = rbqn_core::array::squeeze_num(rbqn_core::array::BqnArr { shape: vec![m, n], data: ArrData::F64(vals), fill: Some(B::m_f64(0.0)), owns: false });
    Some(crate::vm::tag_arr(out))
}

// =============================================================================
// •gpu namespace
// =============================================================================

// NOTE: Explicit f32 kernels (issue #17, option A of #16). Inputs are rounded
// to f32 and results come back as f64 arrays holding the f32 values, so they
// differ from •math.MatMul / •math.Softmax by rounding. No size threshold and
// no exactness gate: the caller asked for the GPU.

/// Cached •gpu namespace object.
static GPU_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_gpu_namespace() -> B {
    let mut guard = GPU_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    let gids = vec![str2gid("matmul"), str2gid("softmax"), str2gid("available"), str2gid("tensor"), str2gid("fetch")];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[m_sys_fn(1116), m_sys_fn(1117), m_sys_fn(1118), m_sys_fn(1119), m_sys_fn(1124)],
    ));

    let ns_b = crate::namespace::store_ns(NS { desc, sc });
    *guard = Some(ns_b);
    ns_b
}

fn gpu_unavailable(name: &str) -> ! {
    let exact = match name {
        "•gpu.MatMul" | "•gpu.Softmax" => format!("; •math.{} is the exact CPU path", &name["•gpu.".len()..]),
        _ => String::new(),
    };
    rbqn_core::error::throw(format!(
        "{name}: no GPU available (CPU-only build, --no-gpu, RBQN_GPU=off, or no adapter){exact}"
    ))
}

/// Shape of a •gpu argument: a resident value's own shape (no download), or a
/// host array's after checking it is numeric. `what` prefixes errors; `kind`
/// names the expected array in the error for an atom.
fn gpu_arg_shape(b: B, what: &str, kind: &str) -> Vec<usize> {
    if let Some(r) = rbqn_core::peek_resident(b) {
        return r.shape.clone();
    }
    let arr = crate::vm::get_arr(b).unwrap_or_else(|| rbqn_core::error::throw(format!("{what} must be a {kind} array")));
    use rbqn_core::array::ArrData;
    if arr.ia() != 0 && !matches!(arr.data, ArrData::Bit(_) | ArrData::I8(_) | ArrData::I16(_) | ArrData::I32(_) | ArrData::F64(_)) {
        rbqn_core::error::throw(format!("{what} must be numeric"));
    }
    arr.shape.clone()
}

/// w •gpu.MatMul x: f32 matrix multiply on the GPU; the result stays resident.
fn gpu_matmul_c2(w: B, x: B) -> B {
    let (ws, xs) = (gpu_arg_shape(w, "•gpu.MatMul: left argument", "rank-2"), gpu_arg_shape(x, "•gpu.MatMul: right argument", "rank-2"));
    if ws.len() != 2 { rbqn_core::error::throw("•gpu.MatMul: left argument must be rank-2"); }
    if xs.len() != 2 { rbqn_core::error::throw("•gpu.MatMul: right argument must be rank-2"); }
    let (m, k, kx, n) = (ws[0], ws[1], xs[0], xs[1]);
    if k != kx {
        rbqn_core::error::throw(format!("•gpu.MatMul: inner dimensions must match: {}≠{}", k, kx));
    }
    let hook = GPU_F32_MATMUL_HOOK.get().unwrap_or_else(|| gpu_unavailable("•gpu.MatMul"));
    // NOTE: wgpu rejects zero-size bindings; an empty product is all zeros (host).
    if m * k * n == 0 {
        return f64_arr(vec![m, n], vec![0.0; m * n]);
    }
    hook(w, x, m, k, n).unwrap_or_else(|| gpu_unavailable("•gpu.MatMul"))
}

/// •gpu.Softmax x: f32 softmax of a rank-1 array, or of each row of a rank-2
/// array; the result stays resident.
fn gpu_softmax_c1(x: B) -> B {
    let shape = gpu_arg_shape(x, "•gpu.Softmax: argument", "numeric");
    if shape.len() != 1 && shape.len() != 2 {
        rbqn_core::error::throw("•gpu.Softmax: argument must be rank-1 or rank-2");
    }
    let hook = GPU_F32_SOFTMAX_HOOK.get().unwrap_or_else(|| gpu_unavailable("•gpu.Softmax"));
    if shape.iter().product::<usize>() == 0 {
        return f64_arr(shape, Vec::new());
    }
    hook(x).unwrap_or_else(|| gpu_unavailable("•gpu.Softmax"))
}

/// •gpu.Tensor x: upload a numeric array once; the result is resident. A
/// resident argument is returned as is; an empty one stays on the host
/// (wgpu has no zero-size buffers).
fn gpu_tensor_c1(x: B) -> B {
    let shape = gpu_arg_shape(x, "•gpu.Tensor: argument", "numeric");
    let hook = GPU_TENSOR_HOOK.get().unwrap_or_else(|| gpu_unavailable("•gpu.Tensor"));
    if rbqn_core::peek_resident(x).is_some() || shape.iter().product::<usize>() == 0 {
        return x;
    }
    hook(x).unwrap_or_else(|| gpu_unavailable("•gpu.Tensor"))
}

/// •gpu.Fetch x: download a resident value (once; later touches read the
/// cached host copy). Any other value is returned unchanged.
fn gpu_fetch_c1(x: B) -> B {
    if rbqn_core::peek_resident(x).is_some() {
        crate::vm::get_arr(x);
    }
    x
}

// =============================================================================
// •rand namespace
// =============================================================================

/// Wyrand PRNG state.
static RAND_STATE: std::sync::LazyLock<Mutex<u64>> = std::sync::LazyLock::new(|| {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    Mutex::new(seed ^ 0xa0761d6478bd642f)
});

fn wyrand(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0xa0761d6478bd642f);
    let a = *state;
    let b = a ^ 0xe7037ed1a0b428db;
    let t = (a as u128).wrapping_mul(b as u128);
    ((t >> 64) ^ t) as u64
}

fn rand_next() -> u64 {
    let mut guard = RAND_STATE.lock().unwrap_or_else(|e| e.into_inner());
    wyrand(&mut guard)
}

/// SysFn indices from here up are seeded-generator methods: RAND_BASE + 4·generator + method.
const RAND_BASE: u32 = 1 << 25;
const RAND_RANGE: u32 = 0;
const RAND_DEAL: u32 = 1;
const RAND_SUBSET: u32 = 2;

/// States of the generators made by •MakeRand, indexed by generator id.
static RAND_GENS: std::sync::LazyLock<Mutex<Vec<u64>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

/// Next value from the global generator (`None`) or from seeded generator `g`.
fn rand_draw(g: Option<usize>) -> u64 {
    match g {
        None => rand_next(),
        Some(g) => {
            let mut gens = RAND_GENS.lock().unwrap_or_else(|e| e.into_inner());
            wyrand(&mut gens[g])
        }
    }
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn rand_call(rel: u32, w: Option<B>, x: B) -> B {
    let (g, method) = (Some((rel / 4) as usize), rel % 4);
    match (method, w) {
        (RAND_RANGE, None) => rand_range_c1(g, x),
        (RAND_RANGE, Some(w)) => rand_range_c2(g, w, x),
        (RAND_DEAL, None) => rand_deal_c1(g, x),
        (RAND_SUBSET, None) => rand_subset_c1(g, x),
        (RAND_SUBSET, Some(w)) => rand_subset_c2(g, w, x),
        _ => rbqn_core::error::throw("•rand: invalid call"),
    }
}

/// •MakeRand seed: a new generator namespace whose sequence depends only on the seed.
fn make_seeded_rand(seed: B) -> B {
    if !seed.is_f64() {
        rbqn_core::error::throw("•MakeRand: 𝕩 must be a number");
    }
    let state = splitmix64(seed.o2f().to_bits());
    let id = {
        let mut gens = RAND_GENS.lock().unwrap_or_else(|e| e.into_inner());
        gens.push(state);
        gens.len() - 1
    };

    use crate::namespace::{str2gid, NSDesc, NS};
    let gids = vec![str2gid("range"), str2gid("deal"), str2gid("subset")];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;
    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let base = RAND_BASE + (id as u32) * 4;
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(base + RAND_RANGE),
            m_sys_fn(base + RAND_DEAL),
            m_sys_fn(base + RAND_SUBSET),
        ],
    ));
    crate::namespace::store_ns(NS { desc, sc })
}

/// Cached •rand namespace object.
static RAND_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_rand_namespace() -> B {
    let mut guard = RAND_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    let gids = vec![
        str2gid("range"),   // 0
        str2gid("deal"),    // 1
        str2gid("subset"),  // 2
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(1121), // Range
            m_sys_fn(1122), // Deal
            m_sys_fn(1123), // Subset
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

fn rand_range_c1(g: Option<usize>, x: B) -> B {
    // •rand.Range n — random integer in [0, n)
    let n = x.o2f().round() as u64;
    if n == 0 { return B::m_f64(0.0); }
    let r = rand_draw(g) % n;
    B::m_f64(r as f64)
}

fn rand_range_c2(g: Option<usize>, w: B, x: B) -> B {
    // shape •rand.Range n — array of random integers in [0, n)
    let n = x.o2f().round() as u64;
    if !w.is_arr() {
        // w is a scalar: produce array of length w
        let len = w.o2f().round() as usize;
        let vals: Vec<f64> = (0..len).map(|_| (rand_draw(g) % n.max(1)) as f64).collect();
        // NOTE: squeezed like CBQN (i32arr), so the GPU sort/grade gates see integer-typed data.
        let arr = rbqn_core::array::squeeze_num(rbqn_core::array::BqnArr::new_vec_f64(vals));
        return crate::vm::tag_arr(arr);
    }
    // w is a shape array: produce shaped array
    let shape_arr = match crate::vm::get_arr(w) {
        Some(a) => a,
        None => rbqn_core::error::throw("•rand.Range: 𝕨 must be a shape"),
    };
    let shape: Vec<usize> = (0..shape_arr.ia())
        .map(|i| shape_arr.get(i).unwrap_or(B::SENTINEL).o2f().round() as usize)
        .collect();
    let total: usize = shape.iter().product();
    let vals: Vec<f64> = (0..total).map(|_| (rand_draw(g) % n.max(1)) as f64).collect();
    let mut arr = rbqn_core::array::BqnArr::new_vec_f64(vals);
    arr.shape = shape;
    crate::vm::tag_arr(rbqn_core::array::squeeze_num(arr))
}

fn rand_deal_c1(g: Option<usize>, x: B) -> B {
    // •rand.Deal n — random permutation of ↕n (Fisher-Yates shuffle)
    let n = x.o2f().round() as usize;
    let mut perm: Vec<f64> = (0..n).map(|i| i as f64).collect();
    for i in (1..n).rev() {
        let j = (rand_draw(g) % (i + 1) as u64) as usize;
        perm.swap(i, j);
    }
    let arr = rbqn_core::array::BqnArr::new_vec_f64(perm);
    crate::vm::tag_arr(arr)
}

fn rand_subset_c1(g: Option<usize>, x: B) -> B {
    // Monadic: treat as •rand.Deal (return permutation)
    rand_deal_c1(g, x)
}

fn rand_subset_c2(g: Option<usize>, w: B, x: B) -> B {
    // k •rand.Subset n — k random distinct indices from ↕n
    let k = w.o2f().round() as usize;
    let n = x.o2f().round() as usize;
    if k > n { rbqn_core::error::throw("•rand.Subset: k > n"); }
    // Fisher-Yates partial shuffle
    let mut pool: Vec<usize> = (0..n).collect();
    let mut result = Vec::with_capacity(k);
    for i in 0..k {
        let j = i + (rand_draw(g) % (n - i) as u64) as usize;
        pool.swap(i, j);
        result.push(pool[i] as f64);
    }
    let arr = rbqn_core::array::BqnArr::new_vec_f64(result);
    crate::vm::tag_arr(arr)
}

// =============================================================================
// •platform namespace
// =============================================================================

/// Cached •platform namespace object.
static PLATFORM_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_platform_namespace() -> B {
    let mut guard = PLATFORM_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    // Fields: os, environment, arch, bqn.impl (mapped as "impl")
    let gids = vec![
        str2gid("os"),
        str2gid("environment"),
        str2gid("arch"),
        str2gid("impl"),
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    // Build os, arch, impl strings as immediate values
    let os_b = str_to_b(std::env::consts::OS); // "linux", "macos", "windows", etc.
    let arch_b = str_to_b(std::env::consts::ARCH);
    let impl_b = str_to_b("RBQN");

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            os_b,              // os — immediate string
            m_sys_fn(1130),    // environment — callable function
            arch_b,            // arch — immediate string
            impl_b,            // impl — immediate string
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

fn platform_env_c1(x: B) -> B {
    // •platform.environment "VAR" — look up environment variable
    let name = b_to_string(x);
    match std::env::var(&name) {
        Ok(val) => str_to_b(&val),
        Err(_) => str_to_b(""), // Return empty string if not found
    }
}

// =============================================================================
// •SH — shell execution
// =============================================================================

fn sh_exec_c1(x: B) -> B {
    let cmd = b_to_string(x);
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(&cmd)
        .output()
        .unwrap_or_else(|e| rbqn_core::error::throw(format!("•SH: failed to run command: {e}")));

    let exit_code = output.status.code().unwrap_or(-1) as f64;
    let stdout_b = str_to_b(&String::from_utf8_lossy(&output.stdout));
    let stderr_b = str_to_b(&String::from_utf8_lossy(&output.stderr));

    crate::vm::tag_arr(rbqn_core::array::BqnArr::from_b_vec(vec![
        B::m_f64(exit_code), stdout_b, stderr_b,
    ]))
}

fn sh_exec_c2(_w: B, x: B) -> B {
    // w •SH x — w is options (ignored for now), x is command or array of command parts
    if x.is_arr()
        && let Some(arr) = crate::vm::get_arr(x)
            && arr.ia() > 0 {
                let cmd_b = arr.get(0).unwrap_or(B::SENTINEL);
                let cmd = b_to_string(cmd_b);
                let mut proc = std::process::Command::new(&cmd);
                for i in 1..arr.ia() {
                    let arg_b = arr.get(i).unwrap_or(B::SENTINEL);
                    proc.arg(b_to_string(arg_b));
                }
                let output = proc.output()
                    .unwrap_or_else(|e| rbqn_core::error::throw(format!("•SH: failed to run: {e}")));
                let exit_code = output.status.code().unwrap_or(-1) as f64;
                let stdout_b = str_to_b(&String::from_utf8_lossy(&output.stdout));
                let stderr_b = str_to_b(&String::from_utf8_lossy(&output.stderr));
                return crate::vm::tag_arr(rbqn_core::array::BqnArr::from_b_vec(vec![
                    B::m_f64(exit_code), stdout_b, stderr_b,
                ]));
            }
    // Fall back to monadic form with x as string command
    sh_exec_c1(x)
}

// =============================================================================
// •bit namespace — bitwise modifier stubs
// =============================================================================

static BIT_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_bit_namespace() -> B {
    let mut guard = BIT_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    // NOTE: CBQN has 9 fields, all 1-modifiers. The BQN compiler strips
    // underscores from modifier names, so register without _ prefix.
    let gids = vec![
        str2gid("cast"),  // 0
        str2gid("not"),   // 1
        str2gid("neg"),   // 2
        str2gid("and"),   // 3
        str2gid("or"),    // 4
        str2gid("xor"),   // 5
        str2gid("add"),   // 6
        str2gid("sub"),   // 7
        str2gid("mul"),   // 8
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_native_md1(70),  // _cast
            m_native_md1(71),  // _not
            m_native_md1(72),  // _neg
            m_native_md1(73),  // _and
            m_native_md1(74),  // _or
            m_native_md1(75),  // _xor
            m_native_md1(76),  // _add
            m_native_md1(77),  // _sub
            m_native_md1(78),  // _mul
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

// =============================================================================
// •term namespace — terminal I/O stubs
// =============================================================================

static TERM_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_term_namespace() -> B {
    let mut guard = TERM_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    let gids = vec![
        str2gid("flush"),
        str2gid("rawmode"),
        str2gid("charb"),
        str2gid("charn"),
        str2gid("outraw"),
        str2gid("errraw"),
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(165), // Flush
            m_sys_fn(163), // RawMode
            m_sys_fn(164), // CharB
            m_sys_fn(166), // CharN
            m_sys_fn(167), // OutRaw
            m_sys_fn(168), // ErrRaw
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

// =============================================================================
// •ns namespace — namespace introspection
// =============================================================================

static NS_NS: std::sync::LazyLock<Mutex<Option<B>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

fn make_ns_namespace() -> B {
    let mut guard = NS_NS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ns_b) = *guard {
        return ns_b;
    }

    use crate::namespace::{str2gid, NSDesc, NS};

    let gids = vec![
        str2gid("keys"),
        str2gid("values"),
        str2gid("has"),
        str2gid("get"),
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;

    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(180), // Keys
            m_sys_fn(181), // Values
            m_sys_fn(182), // Has
            m_sys_fn(183), // Get
        ],
    ));

    let ns = NS { desc, sc };
    let ns_b = crate::namespace::store_ns(ns);
    *guard = Some(ns_b);
    ns_b
}

/// •ns.Keys: given a namespace, return its exported key names as an array of strings.
fn ns_keys_c1(x: B) -> B {
    if !x.is_nsp() {
        rbqn_core::error::throw("•ns.Keys: 𝕩 must be a namespace");
    }
    let ns = crate::namespace::get_ns(x);
    let names: Vec<B> = ns.desc.exp_gids.iter().map(|&gid| str_to_b(&crate::namespace::gid2str(gid))).collect();
    crate::vm::b_vec_to_arr(names)
}

/// •ns.Values: given a namespace, return its exported values as an array.
fn ns_values_c1(x: B) -> B {
    if !x.is_nsp() {
        rbqn_core::error::throw("•ns.Values: 𝕩 must be a namespace");
    }
    let ns = crate::namespace::get_ns(x);
    let vars = ns.sc.vars.borrow_mut();
    let n = ns.desc.exp_gids.len();
    let values: Vec<B> = (0..n).map(|i| {
        if i < vars.len() { vars[i] } else { B::SENTINEL }
    }).collect();
    crate::vm::b_vec_to_arr(values)
}

/// •ns.Has / •ns.Get monadic: CBQN rejects the monadic call
fn ns_monadic_err(_x: B) -> B {
    rbqn_core::error::throw("This function can't be called monadically")
}

/// ns •ns.Has name → 0 or 1
fn ns_has_c2(w: B, x: B) -> B {
    if !w.is_nsp() {
        rbqn_core::error::throw("•ns.Has: 𝕨 must be a namespace");
    }
    let name = b_to_string(x);
    let gid = crate::namespace::str2gid(&name);
    let ns = crate::namespace::get_ns(w);
    B::m_i32(if ns.desc.exp_gids.contains(&gid) { 1 } else { 0 })
}

/// ns •ns.Get name → value
fn ns_get_c2(w: B, x: B) -> B {
    if !w.is_nsp() {
        rbqn_core::error::throw("•ns.Get: 𝕨 must be a namespace");
    }
    let name = b_to_string(x);
    let gid = crate::namespace::str2gid(&name);
    let ns = crate::namespace::get_ns(w);
    match ns.get_by_gid(gid) {
        Some(v) => v,
        None => rbqn_core::error::throw(format!("Field named \"{}\" not found", name)),
    }
}

// =============================================================================
// •HashMap
// =============================================================================

/// SysFn indices from here up are •HashMap methods: HASHMAP_BASE + 8·map + method.
const HASHMAP_BASE: u32 = 1 << 24;

const HM_COUNT: u32 = 0;
const HM_KEYS: u32 = 1;
const HM_HAS: u32 = 2;
const HM_GET: u32 = 3;
const HM_SET: u32 = 4;
const HM_DELETE: u32 = 5;
const HM_VALUES: u32 = 6;

struct HashMapState {
    /// Insertion order; deleted entries stay as None until the next compaction.
    entries: Vec<Option<(u64, B, B)>>,
    /// Content hash of a key → positions in `entries`.
    index: HashMap<u64, Vec<u32>>,
    live: usize,
    /// The namespace handle, returned by Set and Delete.
    ns: B,
}

// NOTE: thread-local like the namespace store: the interpreter is single-threaded.
std::thread_local! {
    static HASHMAPS: std::cell::RefCell<Vec<HashMapState>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Hash by content, consistent with `deep_equal`: 0 and ¯0 agree, arrays hash shape and
/// elements, functions and modifiers hash their tag (equal derived values share it).
fn hash_key(x: B) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    fn go(b: B, h: &mut DefaultHasher) {
        rbqn_core::stack::guard();
        if b.is_f64() {
            let f = b.o2f();
            (if f == 0.0 { 0.0 } else { f }).to_bits().hash(h);
        } else if b.is_arr() {
            if let Some(a) = crate::vm::get_arr(b) {
                a.shape.hash(h);
                for i in 0..a.ia() {
                    go(a.get(i).unwrap_or(B::SENTINEL), h);
                }
            }
        } else if b.is_fun() || b.is_md1() || b.is_md2() {
            (b.0 >> 48).hash(h);
        } else {
            b.0.hash(h);
        }
    }
    let mut h = DefaultHasher::new();
    go(x, &mut h);
    h.finish()
}

impl HashMapState {
    fn find(&self, h: u64, k: B) -> Option<usize> {
        self.index.get(&h)?.iter().map(|&i| i as usize).find(|&i| {
            self.entries[i].is_some_and(|(_, ek, _)| rbqn_core::compare::deep_equal(ek, k))
        })
    }

    fn insert_new(&mut self, h: u64, k: B, v: B) {
        self.index.entry(h).or_default().push(self.entries.len() as u32);
        self.entries.push(Some((h, k, v)));
        self.live += 1;
    }

    fn remove(&mut self, pos: usize) {
        let (h, _, _) = self.entries[pos].take().expect("live entry");
        if let Some(bucket) = self.index.get_mut(&h) {
            bucket.retain(|&i| i as usize != pos);
            if bucket.is_empty() {
                self.index.remove(&h);
            }
        }
        self.live -= 1;
        if self.entries.len() > 32 && self.live * 2 < self.entries.len() {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let old = std::mem::take(&mut self.entries);
        self.index.clear();
        for e in old.into_iter().flatten() {
            self.index.entry(e.0).or_default().push(self.entries.len() as u32);
            self.entries.push(Some(e));
        }
    }

    fn list(&self, vals: bool) -> B {
        let v: Vec<B> = self.entries.iter().flatten().map(|&(_, k, v)| if vals { v } else { k }).collect();
        crate::vm::b_vec_to_arr(v)
    }
}

/// `≢` of an argument as CBQN prints it in the constructor errors.
fn hm_shape_str(x: B) -> String {
    let shape = crate::vm::get_arr(x).map(|a| a.shape.clone()).unwrap_or_default();
    match shape.len() {
        0 => "⟨⟩".to_string(),
        1 => format!("⟨{}⟩", shape[0]),
        _ => shape.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("‿"),
    }
}

/// keys •HashMap vals
fn make_hashmap_instance(w: B, x: B) -> B {
    let is_list = |b: B| b.is_arr() && crate::vm::get_arr(b).is_some_and(|a| a.rank() == 1);
    if !is_list(w) || !is_list(x) {
        rbqn_core::error::throw(format!(
            "𝕨 •HashMap 𝕩: Arguments must be lists ({}≡≢𝕨, {}≡≢𝕩)", hm_shape_str(w), hm_shape_str(x)));
    }
    let (wa, xa) = (crate::vm::get_arr(w).unwrap(), crate::vm::get_arr(x).unwrap());
    let n = wa.ia();
    if n != xa.ia() {
        rbqn_core::error::throw(format!(
            "𝕨 •HashMap 𝕩: 𝕨 and 𝕩 must have the same length ({}≡≠𝕨, {}≡≠𝕩)", n, xa.ia()));
    }
    let mut st = HashMapState { entries: Vec::with_capacity(n), index: HashMap::with_capacity(n), live: 0, ns: B::SENTINEL };
    for i in 0..n {
        let k = wa.get(i).unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));
        let v = xa.get(i).unwrap_or_else(|e| rbqn_core::error::throw_bqn(e));
        let h = hash_key(k);
        if st.find(h, k).is_some() {
            rbqn_core::error::throw("•HashMap: 𝕨 contained duplicate keys");
        }
        st.insert_new(h, k, v);
    }
    let id = HASHMAPS.with(|m| {
        let mut m = m.borrow_mut();
        m.push(st);
        m.len() - 1
    });

    use crate::namespace::{str2gid, NSDesc, NS};
    let gids = vec![
        str2gid("count"),
        str2gid("keys"),
        str2gid("has"),
        str2gid("get"),
        str2gid("set"),
        str2gid("delete"),
        str2gid("values"),
    ];
    let var_am: i32 = gids.len() as i32;
    let var_am_u16 = var_am as u16;
    let desc = Arc::new(NSDesc { var_am, exp_gids: gids });
    let body = Arc::new(crate::block::Body::new(var_am_u16, 0, 0, 0));
    let base = HASHMAP_BASE + (id as u32) * 8;
    let sc = std::rc::Rc::new(crate::scope::Scope::new(
        body,
        None,
        var_am_u16,
        &[
            m_sys_fn(base + HM_COUNT),
            m_sys_fn(base + HM_KEYS),
            m_sys_fn(base + HM_HAS),
            m_sys_fn(base + HM_GET),
            m_sys_fn(base + HM_SET),
            m_sys_fn(base + HM_DELETE),
            m_sys_fn(base + HM_VALUES),
        ],
    ));
    let ns = crate::namespace::store_ns(NS { desc, sc });
    HASHMAPS.with(|m| m.borrow_mut()[id].ns = ns);
    ns
}

/// Method call on a map: `rel` is HASHMAP_BASE-relative, `w` is None for a monadic call.
fn hashmap_call(rel: u32, w: Option<B>, x: B) -> B {
    let (id, method) = ((rel / 8) as usize, rel % 8);
    let monadic_only = |w: Option<B>| {
        if w.is_some() { rbqn_core::error::throw("This function can't be called dyadically"); }
    };
    // NOTE: hash before borrowing the table; hashing and comparing never call back into it.
    let with = |f: &mut dyn FnMut(&mut HashMapState) -> B| HASHMAPS.with(|m| f(&mut m.borrow_mut()[id]));
    match method {
        HM_COUNT => { monadic_only(w); with(&mut |s| B::m_f64(s.live as f64)) }
        HM_KEYS => { monadic_only(w); with(&mut |s| s.list(false)) }
        HM_VALUES => { monadic_only(w); with(&mut |s| s.list(true)) }
        HM_HAS => {
            monadic_only(w);
            let h = hash_key(x);
            with(&mut |s| B::m_f64(if s.find(h, x).is_some() { 1.0 } else { 0.0 }))
        }
        HM_GET => {
            let h = hash_key(x);
            let found = with(&mut |s| match s.find(h, x) {
                Some(i) => s.entries[i].map_or(B::SENTINEL, |(_, _, v)| v),
                None => B::SENTINEL,
            });
            if found.0 != B::SENTINEL.0 { return found; }
            match w {
                Some(d) => d,
                None => rbqn_core::error::throw("(hashmap).Get: key not found"),
            }
        }
        HM_SET => {
            let Some(k) = w else { rbqn_core::error::throw("This function can't be called monadically") };
            let h = hash_key(k);
            with(&mut |s| {
                match s.find(h, k) {
                    Some(i) => s.entries[i] = Some((h, k, x)),
                    None => s.insert_new(h, k, x),
                }
                s.ns
            })
        }
        HM_DELETE => {
            monadic_only(w);
            let h = hash_key(x);
            let r = with(&mut |s| match s.find(h, x) {
                Some(i) => { s.remove(i); s.ns }
                None => B::SENTINEL,
            });
            if r.0 == B::SENTINEL.0 { rbqn_core::error::throw("(hashmap).Delete: key not found"); }
            r
        }
        _ => rbqn_core::error::throw("•HashMap: invalid method"),
    }
}

// ============================================================
// Structural equality for derived functions (used by ≡ and =)
// ============================================================

/// Compare two B values structurally, up to a recursion depth limit.
fn b_struct_equal(w: B, x: B, depth: u32) -> bool {
    if depth > 16 { return false; }
    if w.0 == x.0 { return true; }
    if w.is_f64() && x.is_f64() { return w.o2f() == x.o2f(); }
    if w.is_c32() && x.is_c32() { return w.0 as u32 == x.0 as u32; }
    if w.is_arr() && x.is_arr() {
        let wa = crate::vm::get_arr(w);
        let xa = crate::vm::get_arr(x);
        if let (Some(wa), Some(xa)) = (wa, xa) {
            if wa.shape != xa.shape { return false; }
            for i in 0..wa.ia() {
                let wv = wa.get(i).unwrap_or(B::SENTINEL);
                let xv = xa.get(i).unwrap_or(B::SENTINEL);
                if !b_struct_equal(wv, xv, depth + 1) { return false; }
            }
            return true;
        }
        return false;
    }
    if (w.is_fun() && x.is_fun()) || (w.is_md1() && x.is_md1()) || (w.is_md2() && x.is_md2()) {
        return derived_values_equal(w, x, depth + 1);
    }
    false
}

/// Compare two derived function/modifier values structurally.
/// Two derived values are equal if they have the same kind and the same operands.
pub fn derived_values_equal(w: B, x: B, depth: u32) -> bool {
    if depth > 16 { return false; }
    if w.0 == x.0 { return true; }

    let wid = (w.0 & 0xFFFFFFFFFFFF) >> 3;
    let xid = (x.0 & 0xFFFFFFFFFFFF) >> 3;
    let wd = get_derived(wid);
    let xd = get_derived(xid);

    // Kinds must match
    if wd.kind != xd.kind { return false; }

    // Compare operands based on kind
    match wd.kind {
        DerivedKind::NativeFn { prim_idx: wp } => {
            if let DerivedKind::NativeFn { prim_idx: xp } = xd.kind { wp == xp } else { false }
        }
        DerivedKind::NativeMd1 { prim_idx: wp } => {
            if let DerivedKind::NativeMd1 { prim_idx: xp } = xd.kind { wp == xp } else { false }
        }
        DerivedKind::NativeMd2 { prim_idx: wp } => {
            if let DerivedKind::NativeMd2 { prim_idx: xp } = xd.kind { wp == xp } else { false }
        }
        DerivedKind::SysFn { sys_idx: ws } => {
            if let DerivedKind::SysFn { sys_idx: xs } = xd.kind { ws == xs } else { false }
        }
        DerivedKind::Fork | DerivedKind::Atop | DerivedKind::Md1D | DerivedKind::Md2D
        | DerivedKind::Md2PartialL | DerivedKind::Md2PartialR => {
            b_struct_equal(wd.f, xd.f, depth + 1)
                && b_struct_equal(wd.g, xd.g, depth + 1)
                && b_struct_equal(wd.h, xd.h, depth + 1)
        }
        // Block functions/modifiers: equal only if same block (same Arc pointer)
        DerivedKind::FunBlock | DerivedKind::Md1Block | DerivedKind::Md2Block => {
            // Compare block identity by pointer
            let w_bl_ptr = wd.bl.as_ref().map(|bl| Arc::as_ptr(bl) as usize);
            let x_bl_ptr = xd.bl.as_ref().map(|bl| Arc::as_ptr(bl) as usize);
            // Instance identity includes the environment the block closed over
            let w_sc_ptr = wd.sc.as_ref().map(|sc| std::rc::Rc::as_ptr(sc) as usize);
            let x_sc_ptr = xd.sc.as_ref().map(|sc| std::rc::Rc::as_ptr(sc) as usize);
            w_bl_ptr == x_bl_ptr && w_sc_ptr == x_sc_ptr
        }
        _ => false, // Other derived kinds not compared structurally
    }
}

/// Register derived equality with rbqn-core so that ≡ and = work for functions.
pub fn register_derived_equality() {
    rbqn_core::compare::register_derived_equal_fn(|w, x, depth| {
        derived_values_equal(w, x, depth)
    });
}

#[cfg(test)]
mod sys_value_names_tests {
    use super::*;

    #[test]
    #[cfg_attr(miri, ignore = "•wdpath calls getcwd, unsupported under Miri isolation")]
    fn every_listed_sys_value_resolves() {
        for n in SYS_VALUE_NAMES {
            let key = n.to_lowercase();
            assert!(sys_name_to_b(&key).0 != B::SENTINEL.0, "•{n} does not resolve");
        }
    }

    #[test]
    fn unknown_sys_value_is_sentinel() {
        assert!(sys_name_to_b("nosuchthing").0 == B::SENTINEL.0);
    }
}
