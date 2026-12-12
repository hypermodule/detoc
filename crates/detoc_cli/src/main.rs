#![allow(non_snake_case, non_upper_case_globals)]

mod commands;
mod common;

use std::collections::HashMap;
use std::io::{self, BufWriter, Write};
use anyhow::Result;
use clap::{Parser, Subcommand};
use detoc::io::FAesKey;
use detoc::common::FGuid;

#[derive(Parser, Debug)]
#[command(name = "detoc", disable_version_flag = true)]
pub struct FCliArgs
{
    #[arg(
        short = 'a',
        long = "aes-key",
        global = true,
        value_name = "[GUID=]KEY",
        value_parser = ParseAesKey
    )]
    pub AesKeys: Vec<FAesKeyArg>,

    #[command(subcommand)]
    pub Command: ECommand,
}

#[derive(Subcommand, Debug)]
pub enum ECommand
{
    /// Show info for .utoc (or directory of .utoc files)
    #[command(name = "info")]
    Info(commands::info::FInfoArgs),

    /// List chunks in .utoc or directory
    #[command(name = "list")]
    List(commands::list::FListArgs),

    /// Extract assets from directory of .utoc + .ucas files
    #[command(name = "unpack")]
    Unpack(commands::unpack::FUnpackArgs),

    /// Extract chunk from .utoc + .ucas (or directory of such files)
    #[command(name = "chunk")]
    Chunk(commands::chunk::FChunkArgs),

    /// Pack assets into a .utoc + .ucas container
    #[command(name = "pack")]
    Pack(commands::pack::FPackArgs),
}

fn main() -> Result<()>
{
    let Args = FCliArgs::parse();

    let mut AesKeys = HashMap::new();
    for Entry in Args.AesKeys
    {
        AesKeys.insert(Entry.Guid, Entry.Key);
    }

    match Args.Command
    {
        ECommand::Info(InfoArgs) =>
        {
            RunWithStdout(|Out| commands::info::Run(&InfoArgs, AesKeys, Out))?;
        }
        ECommand::List(ListArgs) =>
        {
            RunWithStdout(|Out| commands::list::Run(&ListArgs, AesKeys, Out))?;
        }
        ECommand::Unpack(UnpackArgs) =>
        {
            commands::unpack::Run(&UnpackArgs, AesKeys)?;
        }
        ECommand::Chunk(ChunkArgs) =>
        {
            commands::chunk::Run(&ChunkArgs, AesKeys)?;
        }
        ECommand::Pack(PackArgs) =>
        {
            commands::pack::Run(&PackArgs)?;
        }
    }

    Ok(())
}

/*
================
AES key parsing
================
*/

#[derive(Debug, Clone)]
pub struct FAesKeyArg
{
    pub Guid: FGuid,
    pub Key: FAesKey,
}

fn ParseAesKey(Value: &str) -> Result<FAesKeyArg>
{
    let (Guid, Key) = match Value.split_once('=')
    {
        Some((GuidStr, KeyStr)) => (FGuid::FromString(GuidStr)?, FAesKey::FromHexString(KeyStr)?),
        None => (FGuid::default(), FAesKey::FromHexString(Value)?),
    };

    Ok(FAesKeyArg { Guid, Key })
}

/*
================
stdout voodoo
================
*/

fn RunWithStdout(Action: impl FnOnce(&mut BufWriter<io::StdoutLock<'_>>) -> Result<()>) -> Result<()>
{
    let mut Out = BufWriter::new(io::stdout().lock());
    let Res = Action(&mut Out).and_then(|()| Ok(Out.flush()?));

    match Res
    {
        Ok(()) => Ok(()),
        Err(Error) if IsBrokenPipe(&Error) => Ok(()),
        Err(Error) => Err(Error),
    }
}

fn IsBrokenPipe(Error: &anyhow::Error) -> bool
{
    Error.chain().any(|Cause| {
        Cause
            .downcast_ref::<io::Error>()
            .is_some_and(|IoErr| IoErr.kind() == io::ErrorKind::BrokenPipe)
    })
}
