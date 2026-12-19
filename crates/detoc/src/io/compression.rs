use std::io::Write;
use anyhow::{Result, bail};
use flate2::{Compression as ZlibCompression, Decompress as ZlibDecompressor, FlushDecompress};
use flate2::write::ZlibEncoder;
use oodle_loader::{CompressionLevel as OodleCompressionLevel, Compressor as OodleCompressor};
use zstd::stream::Encoder as ZstdEncoder;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ECompressionMethod
{
    Zlib,
    Zstd,
    LZ4,
    Oodle,
}

impl ECompressionMethod
{

pub const NAME_LENGTH: usize = 32; // u32

pub fn FromString(MethodName: &str) -> Result<ECompressionMethod>
{
    match MethodName.to_ascii_uppercase().as_str()
    {
        "ZLIB" => Ok(ECompressionMethod::Zlib),
        "ZSTD" => Ok(ECompressionMethod::Zstd),
        "LZ4" => Ok(ECompressionMethod::LZ4),
        "OODLE" => Ok(ECompressionMethod::Oodle),
        _ => bail!("Unsupported compression method: '{}'", MethodName),
    }
}

pub fn ToString(&self) -> &'static str
{
    match self
    {
        ECompressionMethod::Zlib => "Zlib",
        ECompressionMethod::Zstd => "Zstd",
        ECompressionMethod::LZ4 => "LZ4",
        ECompressionMethod::Oodle => "Oodle",
    }
}

pub fn Compress<W: Write>(&self, Input: &[u8], mut Output: W) -> Result<()>
{
    match self
    {
        ECompressionMethod::Zlib =>
        {
            let mut Encoder = ZlibEncoder::new(Output, ZlibCompression::default());
            Encoder.write_all(Input)?;
            Encoder.finish()?;
        }
        ECompressionMethod::Zstd =>
        {
            let mut Encoder = ZstdEncoder::new(Output, 0)?;
            Encoder.write_all(Input)?;
            Encoder.finish()?;
        }
        ECompressionMethod::LZ4 =>
        {
            let Buf = lz4_flex::block::compress(Input);
            Output.write_all(&Buf)?;
        }
        ECompressionMethod::Oodle =>
        {
            let Buf = oodle_loader::oodle()?.compress(Input, OodleCompressor::Kraken, OodleCompressionLevel::Normal)?;
            Output.write_all(&Buf)?;
        }
    }

    Ok(())
}

pub fn Decompress(&self, Input: &[u8], Output: &mut [u8]) -> Result<()>
{
    match self
    {
        ECompressionMethod::Zlib =>
        {
            let mut Decompressor = ZlibDecompressor::new(true);
            Decompressor.decompress(Input, Output, FlushDecompress::Finish)?;

            if Decompressor.total_out() != Output.len() as u64
            {
                bail!("Zlib decompression failed: expected {} bytes but got {}", Output.len(), Decompressor.total_out());
            }
        }
        ECompressionMethod::Zstd =>
        {
            let DecompressedSize = zstd::bulk::decompress_to_buffer(Input, Output)?;

            if DecompressedSize != Output.len()
            {
                bail!("Zstd decompression failed: expected {} bytes but got {}", Output.len(), DecompressedSize);
            }
        }
        ECompressionMethod::LZ4 =>
        {
            let DecompressedSize = lz4_flex::block::decompress_into(Input, Output)?;

            if DecompressedSize != Output.len()
            {
                bail!("LZ4 decompression failed: expected {} bytes but got {}", Output.len(), DecompressedSize);
            }
        }
        ECompressionMethod::Oodle =>
        {
            let Status = oodle_loader::oodle()?.decompress(Input, Output);

            if Status < 0 || Status as usize != Output.len()
            {
                bail!("Oodle decompression failed: expected {} bytes but got {}", Output.len(), Status);
            }
        }
    }

    Ok(())
}

} // impl CompressionMethod
