use std::io::{Read, Seek, Write};
use anyhow::Result;
use crate::io::{BinaryReader, BinaryWriter};

#[derive(Debug)]
pub struct FGuid
{
    A: u32,
    B: u32,
    C: u32,
    D: u32,
}

impl FGuid
{

pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let A = Ar.ReadU32()?;
    let B = Ar.ReadU32()?;
    let C = Ar.ReadU32()?;
    let D = Ar.ReadU32()?;

    Ok(Self { A, B, C, D })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteU32(self.A)?;
    Ar.WriteU32(self.B)?;
    Ar.WriteU32(self.C)?;
    Ar.WriteU32(self.D)?;

    Ok(())
}

} // impl FGuid
