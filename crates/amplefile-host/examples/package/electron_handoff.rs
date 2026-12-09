use serde_json::json;
use std::io::{self, Write};

pub fn write(mut output: impl Write, version: &str) -> io::Result<()> {
    let package = serde_json::to_vec(&json!({ "version": version }))?;
    let header = serde_json::to_vec(&json!({
        "files": {"package.json": {"size": package.len(), "offset": "0"}}
    }))?;
    let header_size = header.len() as u32;
    let aligned_size = header_size.next_multiple_of(4);
    for field in [4, aligned_size + 8, aligned_size + 4, header_size] {
        output.write_all(&field.to_le_bytes())?;
    }
    output.write_all(&header)?;
    output.write_all(&[0; 3][..(aligned_size - header_size) as usize])?;
    output.write_all(&package)
}
