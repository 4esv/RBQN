use crate::eltype::ElType;
use crate::error::{BqnError, Result};
use crate::value::B;

pub type Rank = u8;
pub const RANK_MAX: Rank = 255;

#[derive(Debug)]
pub struct BqnArr {
    pub shape: Vec<usize>,
    pub data: ArrData,
    pub fill: Option<B>,
    /// Element ownership (#161, stage 2b). When true, `data` is `Boxed` and holds
    /// exactly one strong count per host-array element (see `ArrData::Boxed`); dropping
    /// the array releases those counts. False for every array a primitive builds: its
    /// elements are plain handles that someone else keeps alive (leaked, or pinned).
    pub owns: bool,
}

impl Clone for BqnArr {
    /// A clone never owns. Cloning an owning array pins its elements (one extra count
    /// nobody releases), so the clone's raw copies stay valid after the original is freed.
    fn clone(&self) -> Self {
        if self.owns
            && let ArrData::Boxed(v) = &self.data
        {
            for &b in v {
                crate::arrstore::pin(b);
            }
        }
        BqnArr { shape: self.shape.clone(), data: self.data.clone(), fill: self.fill, owns: false }
    }
}

impl BqnArr {
    /// Release the element counts of an owning array (once; idempotent).
    pub(crate) fn release_owned(&mut self) {
        if self.owns {
            self.owns = false;
            if let ArrData::Boxed(v) = &self.data {
                crate::arrstore::release_elems(v);
            }
        }
    }

    /// Move the data out. An owning array's element counts are given up (the elements
    /// stay alive forever), since the caller now holds raw handles.
    pub fn into_data(mut self) -> ArrData {
        self.owns = false;
        std::mem::replace(&mut self.data, ArrData::I8(Vec::new()))
    }

    /// Give up the element counts without releasing them: the elements stay alive
    /// forever. For code that moves `data` out of an array it got by value.
    pub fn disown(&mut self) {
        self.owns = false;
    }
}

impl Drop for BqnArr {
    fn drop(&mut self) {
        self.release_owned();
        crate::arrstore::region_gone(self as *const BqnArr as usize);
    }
}

#[derive(Debug, Clone)]
pub enum ArrData {
    Bit(Vec<u64>),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    F64(Vec<f64>),
    C8(Vec<u8>),
    C16(Vec<u16>),
    C32(Vec<u32>),
    /// Element handles. INVARIANT (#161): when the owning `BqnArr.owns` is set, this vector
    /// holds exactly one strong count per host-array element (numbers, chars, functions and
    /// device-tagged values carry none), and `BqnArr::drop` releases them, so freeing the
    /// outer array frees elements nobody else holds. Constructing such an array from an
    /// `Owned` slot moves the slot's count in; from a `Borrowed(b)` it shares a new count.
    /// When `owns` is clear (every primitive-built array) the elements are raw handles kept
    /// alive by someone else and the array releases nothing. Reading an element out never
    /// takes the array's count: it shares one (`share`) or stays `Borrowed`.
    Boxed(Vec<B>),
    /// Device-resident data (`•gpu.Tensor`). Lives only in the resident table:
    /// `get_arr` downloads it first, so primitives never see this variant.
    Gpu(GpuData),
}

/// Element type of a device-resident buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuDType {
    F32,
    I32,
}

/// A device buffer, opaque to core (the GPU runtime downcasts it).
#[derive(Clone)]
pub struct GpuData {
    pub buf: std::sync::Arc<dyn std::any::Any + Send + Sync>,
    pub dtype: GpuDType,
}

impl std::fmt::Debug for GpuData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GpuData({:?})", self.dtype)
    }
}

impl ArrData {
    pub fn el_type(&self) -> ElType {
        match self {
            ArrData::Bit(_) => ElType::Bit,
            ArrData::I8(_) => ElType::I8,
            ArrData::I16(_) => ElType::I16,
            ArrData::I32(_) => ElType::I32,
            ArrData::F64(_) => ElType::F64,
            ArrData::C8(_) => ElType::C8,
            ArrData::C16(_) => ElType::C16,
            ArrData::C32(_) => ElType::C32,
            ArrData::Boxed(_) => ElType::B,
            ArrData::Gpu(g) => match g.dtype {
                GpuDType::F32 => ElType::F64,
                GpuDType::I32 => ElType::I32,
            },
        }
    }

    pub fn len(&self) -> usize {
        match self {
            ArrData::Bit(v) => {
                // bit arrays store ia separately, but for now use bit count heuristic
                // actual ia is in BqnArr.shape product
                v.len() * 64 // overestimate; real length from shape
            }
            ArrData::I8(v) => v.len(),
            ArrData::I16(v) => v.len(),
            ArrData::I32(v) => v.len(),
            ArrData::F64(v) => v.len(),
            ArrData::C8(v) => v.len(),
            ArrData::C16(v) => v.len(),
            ArrData::C32(v) => v.len(),
            ArrData::Boxed(v) => v.len(),
            ArrData::Gpu(_) => 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl BqnArr {
    pub fn ia(&self) -> usize {
        self.shape.iter().copied().product::<usize>()
    }

    pub fn rank(&self) -> Rank {
        self.shape.len() as Rank
    }

    pub fn el_type(&self) -> ElType {
        self.data.el_type()
    }

    pub fn get(&self, i: usize) -> Result<B> {
        if i >= self.ia() {
            return Err(BqnError::Domain(format!("Index {i} out of bounds")));
        }
        Ok(match &self.data {
            ArrData::Bit(v) => {
                let word = i / 64;
                let bit = i % 64;
                B::m_i32(((v[word] >> bit) & 1) as i32)
            }
            ArrData::I8(v) => B::m_i32(v[i] as i32),
            ArrData::I16(v) => B::m_i32(v[i] as i32),
            ArrData::I32(v) => B::m_i32(v[i]),
            ArrData::F64(v) => B::m_f64(v[i]),
            ArrData::C8(v) => B::m_c32(v[i] as u32),
            ArrData::C16(v) => B::m_c32(v[i] as u32),
            ArrData::C32(v) => B::m_c32(v[i]),
            ArrData::Boxed(v) => v[i],
            ArrData::Gpu(_) => return Err(BqnError::Domain("device-resident data read without download".into())),
        })
    }

    pub fn i32_iter(&self) -> Result<Vec<i32>> {
        match &self.data {
            ArrData::Bit(v) => {
                let ia = self.ia();
                Ok((0..ia)
                    .map(|i| ((v[i / 64] >> (i % 64)) & 1) as i32)
                    .collect())
            }
            ArrData::I8(v) => Ok(v.iter().map(|&x| x as i32).collect()),
            ArrData::I16(v) => Ok(v.iter().map(|&x| x as i32).collect()),
            ArrData::I32(v) => Ok(v.clone()),
            ArrData::F64(v) => v
                .iter()
                .map(|&x| {
                    let i = x as i32;
                    if x == i as f64 {
                        Ok(i)
                    } else {
                        Err(BqnError::Type("Expected integer".into()))
                    }
                })
                .collect(),
            ArrData::Boxed(v) if v.is_empty() || v.iter().all(|b| b.is_f64()) => {
                v.iter().map(|b| {
                    let x = b.o2f();
                    let i = x as i32;
                    if x == i as f64 {
                        Ok(i)
                    } else {
                        Err(BqnError::Type("Expected integer".into()))
                    }
                }).collect()
            }
            _other => {
                Err(BqnError::Type("Expected numeric array".into()))
            }
        }
    }

    /// Returns code points as u32 for character arrays, errors for non-char data.
    pub fn c32_iter(&self) -> Result<Vec<u32>> {
        match &self.data {
            ArrData::C8(v) => Ok(v.iter().map(|&x| x as u32).collect()),
            ArrData::C16(v) => Ok(v.iter().map(|&x| x as u32).collect()),
            ArrData::C32(v) => Ok(v.clone()),
            ArrData::Boxed(v) if !v.is_empty() && v.iter().all(|b| b.is_c32()) => {
                Ok(v.iter().map(|b| b.0 as u32).collect())
            }
            _ => Err(BqnError::Type("Expected character array".into())),
        }
    }

    /// Returns true if this array contains character data.
    pub fn is_char_arr(&self) -> bool {
        matches!(
            &self.data,
            ArrData::C8(_) | ArrData::C16(_) | ArrData::C32(_)
        ) || matches!(&self.data, ArrData::Boxed(v) if !v.is_empty() && v.iter().all(|b| b.is_c32()))
    }

    /// Returns true if this array contains numeric data.
    /// NOTE: Empty Boxed arrays are treated as numeric (valid for pervasive ops).
    pub fn is_num_arr(&self) -> bool {
        matches!(
            &self.data,
            ArrData::Bit(_) | ArrData::I8(_) | ArrData::I16(_) | ArrData::I32(_) | ArrData::F64(_)
        ) || matches!(&self.data, ArrData::Boxed(v) if v.is_empty() || v.iter().all(|b| b.is_f64()))
    }

    pub fn f64_iter(&self) -> Result<Vec<f64>> {
        // NOTE: empty arrays can store a dummy element; yield exactly ia() values.
        let ia = self.ia();
        match &self.data {
            ArrData::Bit(v) => {
                Ok((0..ia)
                    .map(|i| ((v[i / 64] >> (i % 64)) & 1) as f64)
                    .collect())
            }
            ArrData::I8(v) => Ok(v.iter().take(ia).map(|&x| x as f64).collect()),
            ArrData::I16(v) => Ok(v.iter().take(ia).map(|&x| x as f64).collect()),
            ArrData::I32(v) => Ok(v.iter().take(ia).map(|&x| x as f64).collect()),
            ArrData::F64(v) => Ok(v[..ia.min(v.len())].to_vec()),
            other => {
                // Handle Boxed arrays where all elements are f64 scalars (or empty)
                if let ArrData::Boxed(v) = other
                    && (v.is_empty() || v.iter().all(|b| b.is_f64())) {
                        return Ok(v.iter().map(|b| b.o2f()).collect());
                    }
                Err(BqnError::Type("Expected numeric array".into()))
            }
        }
    }

    pub fn new_vec_i32(data: Vec<i32>) -> Self {
        let len = data.len();
        BqnArr {
            shape: vec![len],
            data: ArrData::I32(data),
            fill: Some(B::m_i32(0)),
            owns: false,
        }
    }

    pub fn new_vec_f64(data: Vec<f64>) -> Self {
        let len = data.len();
        BqnArr {
            shape: vec![len],
            data: ArrData::F64(data),
            fill: Some(B::m_f64(0.0)),
            owns: false,
        }
    }

    pub fn new_vec_b(data: Vec<B>) -> Self {
        let len = data.len();
        BqnArr {
            shape: vec![len],
            data: ArrData::Boxed(data),
            fill: None,
            owns: false,
        }
    }

    pub fn new_vec_c32(data: Vec<u32>) -> Self {
        let len = data.len();
        BqnArr {
            shape: vec![len],
            data: ArrData::C32(data),
            fill: Some(B::m_c32(b' ' as u32)),
            owns: false,
        }
    }

    pub fn empty_vec() -> Self {
        BqnArr {
            shape: vec![0],
            data: ArrData::Boxed(vec![]),
            fill: None,
            owns: false,
        }
    }

    pub fn empty_harr() -> Self {
        Self::empty_vec()
    }

    pub fn from_b_vec(data: Vec<B>) -> Self {
        Self::new_vec_b(data)
    }

    pub fn with_shape(mut self, shape: Vec<usize>) -> Self {
        self.shape = shape;
        self
    }
}

/// Convert a Vec<B> of elements into the most specific typed array possible.
/// Prefers numeric array if all elements are f64/int, char array if all char,
/// and falls back to Boxed. Use this instead of BqnArr::new_vec_b wherever
/// the elements were produced by arr.get(i) (which promotes stored types to B).
pub fn typed_arr_from_b_vec(elems: Vec<B>, shape: Vec<usize>, fill: Option<B>) -> BqnArr {
    if !elems.is_empty() {
        // One pass decides "all numbers" and "all i32-exact" (squeeze_num's test);
        // integer results go straight to i32 and skip the F64 round trip.
        let mut all_f64 = true;
        let mut all_int = true;
        for b in &elems {
            if !b.is_f64() {
                all_f64 = false;
                break;
            }
            let v = b.o2f();
            all_int &= v == (v as i32) as f64;
        }
        if all_f64 && all_int {
            let vals: Vec<i32> = elems.iter().map(|b| b.o2f() as i32).collect();
            return BqnArr {
                shape,
                data: squeeze_i32(vals),
                fill: fill.or(Some(B::m_f64(0.0))),
                owns: false,
            };
        }
        if all_f64 {
            let vals: Vec<f64> = elems.iter().map(|b| b.o2f()).collect();
            let arr = BqnArr {
                shape,
                data: ArrData::F64(vals),
                fill: fill.or(Some(B::m_f64(0.0))),
                owns: false,
            };
            return squeeze_num(arr);
        }
        if elems.iter().all(|b| b.is_c32()) {
            let vals: Vec<u32> = elems.iter().map(|b| b.0 as u32).collect();
            return BqnArr {
                shape,
                data: ArrData::C32(vals),
                fill: fill.or(Some(B::m_c32(b' ' as u32))),
                owns: false,
            };
        }
    }
    BqnArr {
        shape,
        data: ArrData::Boxed(elems),
        fill,
        owns: false,
    }
}

/// As `typed_arr_from_b_vec`, for `elems` that hold one strong count per host-array element
/// (moved in by the caller). If the result is boxed and holds a host array it owns those
/// counts (`owns`, see `ArrData::Boxed`); a host-array fill is pinned, since the array does
/// not release it. When the elements collapse to a numeric or character array there is
/// nothing to own.
pub fn typed_arr_from_counted(elems: Vec<B>, shape: Vec<usize>, fill: Option<B>) -> BqnArr {
    let mut a = typed_arr_from_b_vec(elems, shape, fill);
    a.seal_counted();
    a
}

impl BqnArr {
    /// Declare that a boxed `data` holds one count per host-array element (set `owns`
    /// when there is any), and pin a host-array fill.
    pub fn seal_counted(&mut self) {
        if let ArrData::Boxed(v) = &self.data
            && v.iter().any(|&b| crate::arrstore::is_owned_kind(b))
        {
            self.owns = true;
            if let Some(f) = self.fill {
                crate::arrstore::pin(f);
            }
        }
    }
}

// Squeeze: try to narrow an f64 array to a smaller integer type
pub fn squeeze_num(arr: BqnArr) -> BqnArr {
    if arr.el_type() != ElType::F64 {
        return arr;
    }
    let vals = match &arr.data {
        ArrData::F64(v) => v,
        _ => return arr,
    };

    let mut all_bit = true;
    let mut all_i8 = true;
    let mut all_i16 = true;
    let mut all_i32 = true;

    for &v in vals {
        let i = v as i32;
        if v != i as f64 {
            all_bit = false;
            all_i8 = false;
            all_i16 = false;
            all_i32 = false;
            break;
        }
        if v != 0.0 && v != 1.0 {
            all_bit = false;
        }
        if i != i as i8 as i32 {
            all_i8 = false;
        }
        if i != i as i16 as i32 {
            all_i16 = false;
        }
        all_i32 = true; // already checked v == i as f64
    }

    let data = if all_bit {
        let ia = vals.len();
        let nwords = ia.div_ceil(64);
        let mut words = vec![0u64; nwords];
        for (i, &v) in vals.iter().enumerate() {
            if v == 1.0 {
                words[i / 64] |= 1 << (i % 64);
            }
        }
        ArrData::Bit(words)
    } else if all_i8 {
        ArrData::I8(vals.iter().map(|&v| v as i8).collect())
    } else if all_i16 {
        ArrData::I16(vals.iter().map(|&v| v as i16).collect())
    } else if all_i32 {
        ArrData::I32(vals.iter().map(|&v| v as i32).collect())
    } else {
        return arr;
    };

    let mut arr = arr;
    BqnArr {
        shape: std::mem::take(&mut arr.shape),
        data,
        fill: arr.fill,
        owns: false,
    }
}

/// Narrow an i32 vector to the smallest type `squeeze_num` would pick
/// (Bit, I8, I16, I32) with one min/max pass and no F64 round trip.
pub fn squeeze_i32(vals: Vec<i32>) -> ArrData {
    let (mut lo, mut hi) = (0i32, 0i32);
    for &v in &vals {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if lo >= 0 && hi <= 1 {
        let mut words = vec![0u64; vals.len().div_ceil(64)];
        for (i, &v) in vals.iter().enumerate() {
            words[i / 64] |= (v as u64) << (i % 64);
        }
        ArrData::Bit(words)
    } else if lo >= i8::MIN as i32 && hi <= i8::MAX as i32 {
        ArrData::I8(vals.iter().map(|&v| v as i8).collect())
    } else if lo >= i16::MIN as i32 && hi <= i16::MAX as i32 {
        ArrData::I16(vals.iter().map(|&v| v as i16).collect())
    } else {
        ArrData::I32(vals)
    }
}
