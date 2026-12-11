use std::cell::RefCell;
use std::io::Write;
use anyhow::{Context, Result, bail};
use flate2::{Compression as ZlibCompression, Decompress as ZlibDecompressor, FlushDecompress};
use flate2::write::ZlibEncoder;
use oozextract::Extractor as OozExtractor;
use zstd::stream::Encoder as ZstdEncoder;

thread_local!
{
    static OOZ_EXTRACTOR: RefCell<OozExtractor> = RefCell::new(OozExtractor::new());
}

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
        _ => bail!("Unknown compression method: '{}'", MethodName),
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
            let mut Encoder = ZlibEncoder::new(Output, ZlibCompression::best());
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
            bail!("Oodle compression is currently not supported");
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
                bail!("Zlib decompression failed: expected {} bytes but got {}",
                    Output.len(), Decompressor.total_out());
            }
        }
        ECompressionMethod::Zstd =>
        {
            let DecompressedSize = zstd::bulk::decompress_to_buffer(Input, Output)?;

            if DecompressedSize != Output.len()
            {
                bail!("Zstd decompression failed: expected {} bytes but got {}",
                    Output.len(), DecompressedSize);
            }
        }
        ECompressionMethod::LZ4 =>
        {
            let DecompressedSize = lz4_flex::block::decompress_into(Input, Output)?;

            if DecompressedSize != Output.len()
            {
                bail!("LZ4 decompression failed: expected {} bytes but got {}",
                    Output.len(), DecompressedSize);
            }
        }
        ECompressionMethod::Oodle =>
        {
            let DecompressedSize = OOZ_EXTRACTOR
                .with_borrow_mut(|extractor| extractor.read_from_slice(Input, Output))
                .context("Oodle decompression failed")?;

            if DecompressedSize != Output.len()
            {
                bail!("Oodle decompression failed: expected {} bytes but got {}",
                    Output.len(), DecompressedSize);
            }
        }
    }

    Ok(())
}

} // impl CompressionMethod
