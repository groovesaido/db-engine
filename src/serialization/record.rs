use std::char::MAX;

use crate::{btree::MAX_PAYLOAD, error::*};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Bool(bool),
    Text(String),
    Blob(Vec<u8>),
}
//type identifiers
const TAG_NULL: u8 = 0;
const TAG_INT: u8 = 1;
const TAG_REAL: u8 = 2;
const TAG_BOOL: u8 = 3;
const TAG_TEXT: u8 = 4;
const TAG_BLOB: u8 = 5;

fn put_bytes(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) -> Result<()> {
    //check payload size
    if bytes.len() > MAX_PAYLOAD {
        return Err(Error::PayloadTooLarge);
    }
    //append type tag
    out.push(tag);
    //append payload length
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    //append payload
    out.extend_from_slice(bytes);
    Ok(())
}
pub fn encode_row(value: &[Value]) -> Result<Vec<u8>> {
    //check number of values in a row
    if value.len() > u16::MAX as usize {
        return Err(Error::PayloadTooLarge);
    }
    let mut out = Vec::new();
    //store number of values in a row
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    for v in value {
        match v {
            Value::Null => out.push(TAG_NULL),
            Value::Int(i) => {
                out.push(TAG_INT);
                out.extend_from_slice(&i.to_le_bytes());
            }
            Value::Real(f) => {
                out.push(TAG_REAL);
                out.extend_from_slice(&f.to_le_bytes());
            }
            Value::Bool(b) => {
                out.push(TAG_BOOL);
                out.push(*b as u8);
            }
            Value::Text(s) => put_bytes(&mut out, TAG_TEXT, s.as_bytes())?,
            Value::Blob(b) => put_bytes(&mut out, TAG_BLOB, b)?,
        }
    }
    if out.len() > MAX_PAYLOAD {
        return Err(Error::PayloadTooLarge);
    }
    Ok(out)
}
