use std::sync::Arc;

use rbqn_core::{Val, value::B};

use crate::namespace::NSDesc;
use crate::scope::Scope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompKind {
    Unknown,
    Repl,
}

/// What every block of one compiled program shares. It owns a count of each array here,
/// so a program's constants and source are freed with its last block (#174). The bytecode
/// embeds `objs` handles as immediates: a constant pushed on the stack takes a count of
/// its own (`Slot::read`).
#[derive(Debug)]
pub struct Comp {
    pub src: Val,
    pub fullpath: Val,
    pub indices: Val,
    pub name_list: Val,
    pub objs: Vec<Val>,
    pub kind: CompKind,
    pub block_am: u32,
}

#[derive(Debug)]
pub struct Body {
    pub bc: Vec<u32>,
    pub bc_offset: usize,
    pub bl: Option<Arc<Block>>,
    pub ns_desc: Option<Arc<NSDesc>>,
    pub max_stack: u32,
    pub max_psc: u16,
    pub var_am: u16,
    pub exists: bool,
    pub var_data: Vec<i32>,
    // NOTE: GIDs for all variable slots (including implicit args). Used by
    // namespace destructuring (⟨a⟩←ns) to map slot index → field name GID.
    // Entry is -1 if no GID is known for that slot.
    // NOTE: behind a Mutex because the REPL's persistent scope keeps its first
    // line's body and refreshes this table as later lines add names (#87).
    pub all_var_gids: std::sync::Mutex<Vec<i32>>,
}

impl Body {
    pub fn new(var_am: u16, bc_offset: usize, max_stack: u32, max_psc: u16) -> Self {
        Body {
            bc: Vec::new(),
            bc_offset,
            bl: None,
            ns_desc: None,
            max_stack,
            max_psc,
            var_am,
            exists: true,
            var_data: vec![-1; var_am as usize * 2],
            all_var_gids: std::sync::Mutex::new(vec![-1; var_am as usize]),
        }
    }

    pub fn fail_body() -> Self {
        let mut b = Body::new(6, 0, 1, 0);
        b.exists = false;
        b
    }
}

#[derive(Debug)]
pub struct Block {
    pub comp: Arc<Comp>,
    pub ty: u8,
    pub imm: bool,
    pub bc: Vec<i32>,
    pub map: Vec<i32>,
    pub blocks: Vec<Arc<Block>>,
    pub body_count: usize,
    pub bodies: Vec<Arc<Body>>,
    pub dy_body: Option<Arc<Body>>,
    pub inv_m_body: Option<Arc<Body>>,
    pub inv_x_body: Option<Arc<Body>>,
    pub inv_w_body: Option<Arc<Body>>,
}

pub fn arg_count(ty: u8, imm: bool) -> i32 {
    (if imm { 0 } else { 3 }) + ty as i32 + if ty > 0 { 1 } else { 0 }
}

pub fn block_given_vars(bl: &Block) -> i32 {
    arg_count(bl.ty, bl.imm)
}

pub fn eval_fun_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    if bl.imm {
        crate::vm::exec_block(&bl, bl.bodies[0].clone(), psc)
    } else {
        crate::derive::m_fun_block(bl, psc)
    }
}

pub fn m_md1_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    crate::derive::m_md1_block_val(bl, psc)
}

pub fn m_md2_block(bl: Arc<Block>, psc: std::rc::Rc<Scope>) -> B {
    crate::derive::m_md2_block_val(bl, psc)
}
