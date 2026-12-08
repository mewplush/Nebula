//! `nebrt` — runtime da linguagem Nebula (Stage 4).
//!
//! Contém os valores, as operações de runtime, os builtins e a ABIstable
//! em C (`ffi`) usados pelo interpretador de referência e pelos backends
//! IR/VM do crate `rustneb`.

pub mod ast;
pub mod builtins;
pub mod error;
pub mod ffi;
pub mod fmt;
pub mod janela;
pub mod lexer;
pub mod ops;
pub mod parser;
pub mod resolver;
pub mod value;

pub use ops::{binop_values, eq_val, error_to_value, member_get_value};
pub use value::{Class, DictKey, DictVal, Env, Func, Globals, IRClosure, IRMethodRef, Instance, Module, Value};
