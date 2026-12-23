//! The WebAssembly boundary: JSON text in, JSON text out.
//!
//! Plain exported functions instead of wasm-bindgen, so building needs nothing
//! but cargo. The page keeps one table. Text goes in through a buffer the page
//! asks for with `table_buffer(len)` and fills; every call answers with the
//! length of its answer, which stays at `table_answer()` until the next call.
//! An answer is `{"ok": ...}` or `{"error": "..."}`.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{NewTable, Table};

#[derive(Default)]
struct Module {
    table: Option<Table>,
    input: Vec<u8>,
    answer: Vec<u8>,
}

thread_local! {
    static MODULE: RefCell<Module> = RefCell::default();
}

#[derive(Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
enum Call {
    Open { table: NewTable },
    Resume { record: Value, seed: u64 },
    Act { seat: usize, action: String, payload: Value, now: String },
    View { seat: usize },
    Record,
}

fn answer(table: &mut Option<Table>, input: &[u8]) -> Result<Value, String> {
    let call: Call = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    match call {
        Call::Open { table: new } => {
            *table = Some(Table::open(&new)?);
            return Ok(Value::Null);
        }
        Call::Resume { record, seed } => {
            *table = Some(Table::resume(record, seed)?);
            return Ok(Value::Null);
        }
        _ => {}
    }
    let table = table.as_mut().ok_or("No game is open.")?;
    match call {
        Call::Act { seat, action, payload, now } => table.act(seat, &action, &payload, &now).map(|()| Value::Null),
        Call::View { seat } => table.view(seat),
        Call::Record => Ok(table.record().clone()),
        Call::Open { .. } | Call::Resume { .. } => unreachable!("answered above"),
    }
}

/// Makes room for `len` bytes of input and says where to write them.
#[unsafe(no_mangle)]
pub extern "C" fn table_buffer(len: usize) -> *mut u8 {
    MODULE.with_borrow_mut(|m| {
        m.input = vec![0; len];
        m.input.as_mut_ptr()
    })
}

/// Runs the call in the input buffer and gives the length of the answer.
#[unsafe(no_mangle)]
pub extern "C" fn table_call() -> usize {
    MODULE.with_borrow_mut(|m| {
        let input = std::mem::take(&mut m.input);
        let out = match answer(&mut m.table, &input) {
            Ok(value) => json!({ "ok": value }),
            Err(message) => json!({ "error": message }),
        };
        m.answer = out.to_string().into_bytes();
        m.answer.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn table_answer() -> *const u8 {
    MODULE.with_borrow(|m| m.answer.as_ptr())
}
