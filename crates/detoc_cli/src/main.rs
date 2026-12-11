#![allow(non_snake_case, non_upper_case_globals)]

mod commands;
mod common;

use std::collections::HashMap;
use std::io::{self, BufWriter, Write};
use anyhow::Result;
use clap::{Parser, Subcommand};
use detoc::io::AesKey;
use detoc::common::FGuid;

#[derive(Parser, Debug)]
#[command(name = "detoc", version)]
pub struct CliArgs
{
    #[arg(
        short = 'a',
        long = "aes-key",
        global = true,
        value_name = "[GUID=]KEY",
        value_parser = ParseAesKey
    )]
    pub AesKeys: Vec<AesKeyArg>,

    #[command(subcommand)]
    pub Command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command
{
    /// Show info for .utoc (or directory of .utoc files)
    #[command(name = "info")]
    Info(commands::info::InfoArgs),

    /// List chunks in .utoc or directory
    #[command(name = "list")]
    List(commands::list::ListArgs),

    /// Extract assets from directory of .utoc + .ucas files
    #[command(name = "unpack")]
    Unpack(commands::unpack::UnpackArgs),

    /// Extract chunk from .utoc + .ucas (or directory of such files)
    #[command(name = "chunk")]
    Chunk(commands::chunk::ChunkArgs),

    /// Pack assets into a .utoc + .ucas container
    #[command(name = "pack")]
    Pack(commands::pack::PackArgs),
}

fn main() -> Result<()>
{
    let Args = CliArgs::parse();

    let mut AesKeys = HashMap::new();
    for Entry in Args.AesKeys
    {
        AesKeys.insert(Entry.Guid, Entry.Key);
    }

    match Args.Command
    {
        Command::Info(InfoArgs) =>
        {
            RunWithStdout(|Out| commands::info::Run(&InfoArgs, AesKeys, Out))?;
        }
        Command::List(ListArgs) =>
        {
            RunWithStdout(|Out| commands::list::Run(&ListArgs, AesKeys, Out))?;
        }
        Command::Unpack(UnpackArgs) =>
        {
            commands::unpack::Run(&UnpackArgs, AesKeys)?;
        }
        Command::Chunk(ChunkArgs) =>
        {
            commands::chunk::Run(&ChunkArgs, AesKeys)?;
        }
        Command::Pack(PackArgs) =>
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
pub struct AesKeyArg
{
    pub Guid: FGuid,
    pub Key: AesKey,
}

fn ParseAesKey(Value: &str) -> Result<AesKeyArg>
{
    let (Guid, Key) = match Value.split_once('=')
    {
        Some((GuidStr, KeyStr)) => (FGuid::FromString(GuidStr)?, AesKey::FromHexString(KeyStr)?),
        None => (FGuid::default(), AesKey::FromHexString(Value)?),
    };

    Ok(AesKeyArg { Guid, Key })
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
