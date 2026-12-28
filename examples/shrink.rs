use filecompact::{Options, compress};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: shrink <file.png>")?;
    let input = std::fs::read(&path)?;
    let output = compress(&input, &Options::default())?;
    std::fs::write("output.png", &output.data)?;
    println!("{} -> {} bytes", input.len(), output.data.len());
    Ok(())
}
