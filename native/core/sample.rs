// The host emits one compact JSON object. Insert a literal inside its only
// string, preserving all JSON escapes and Unicode in the original.
use std::io::{self, Read};
fn main() -> io::Result<()> {
    let mut line = String::new();
    io::stdin().take(65537).read_to_string(&mut line)?;
    let rest = line
        .strip_prefix("{\"text\":\"")
        .ok_or(io::ErrorKind::InvalidData)?;
    print!("{{\"text\":\"[ASTAROT] {rest}");
    Ok(())
}
