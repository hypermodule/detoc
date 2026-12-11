use aes::Aes256Dec;
use aes::cipher::{BlockCipherDecrypt, KeyInit};
use anyhow::{Result, anyhow};

#[derive(Debug, Clone)]
pub struct FAesKey(Aes256Dec);

impl FAesKey
{

pub const BLOCK_SIZE: usize = 16;
    
pub fn FromHexString(HexString: &str) -> Result<FAesKey>
{
    let HexDigits = HexString
        .strip_prefix("0x")
        .filter(|s| s.len() == 64)
        .ok_or_else(|| anyhow!("expected 0x-prefixed 64-character hex key"))?;

    let mut KeyBytes = [0u8; 32];
    hex::decode_to_slice(HexDigits, &mut KeyBytes)?;

    Ok(FAesKey(Aes256Dec::new(&KeyBytes.into())))
}

pub fn Decrypt(&self, Buffer: &mut [u8])
{
    let (Blocks, _) = Buffer.as_chunks_mut::<{Self::BLOCK_SIZE}>();

    for Block in Blocks
    {
        self.0.decrypt_block(Block.into());
    }
}

} // impl FAesKey
