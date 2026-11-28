use std::fs;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use anyhow::{bail, Result, ensure};
use clap::{Args, ValueEnum};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use detoc::common::{EIoChunkType, EngineVersion, FGuid, FIoChunkId};
use detoc::container::FIoStoreEnvironment;
use detoc::io::AesKey;

const ENGINE_VERSIONS: [&str; 8] = ["UE5_0", "UE5_1", "UE5_2", "UE5_3", "UE5_4", "UE5_5", "UE5_6", "UE5_7"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UnpackFormat
{
    Legacy,
    Zen,
}

#[derive(Debug, Args)]
pub struct UnpackArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Input: PathBuf,

    /// Engine version (required when extracting to legacy format)
    #[arg(
        long = "version",
        ignore_case = true,
        required_if_eq("Format", "legacy"),
        value_parser = PossibleValuesParser::new(ENGINE_VERSIONS).try_map(|Val| EngineVersion::FromString(&Val))
    )]
    pub Version: Option<EngineVersion>,

    /// Output format
    #[arg(long = "format", value_enum, default_value_t = UnpackFormat::Legacy)]
    pub Format: UnpackFormat,

    /// Output directory
    #[arg(short = 'o', long = "output", default_value = "./DetocOutput")]
    pub Output: PathBuf,

    /// Only unpack packages whose path contains SUBSTRING (can be specified multiple times)
    #[arg(short = 'f', long = "filter", value_name = "SUBSTRING")]
    pub Filters: Vec<String>,

    /// Run full unpack logic but without writing anything to disk (useful for testing)
    #[arg(long = "dry-run")]
    pub bDryRun: bool,

    /// Allow parallel unpacking
    #[arg(long = "parallel", default_value_t = true)]
    pub bParallel: bool,

    /// Also extract ScriptObjects to <output>/scriptobjects.bin
    #[arg(long = "script-objects")]
    pub bScriptObjects: bool,
}

pub fn Run(Args: &UnpackArgs, AesKeys: &HashMap<FGuid, AesKey>) -> Result<()>
{
    ValidateInputPath(Args)?;

    let Env = FIoStoreEnvironment::Open(&Args.Input, AesKeys)?;
    ensure!(!Env.Containers.is_empty(), "No .utoc containers found in '{}'", Args.Input.display());

    if Args.Format == UnpackFormat::Legacy
    {
        let ScriptObjectsChunkId = FIoChunkId::New(0, 0, EIoChunkType::ScriptObjects);

        if !Env.HasChunk(ScriptObjectsChunkId)
        {
            bail!("No global.utoc found in '{}'", Args.Input.display());
        }
    }

    match Args.Format
    {
        UnpackFormat::Zen =>
        {
            let mut UnpackCount = 0;

            for Package in Env.Packages()
            {
                let ChunkId = FIoChunkId::FromPackageId(Package.Id, 0, EIoChunkType::ExportBundleData);

                let RelPath = match Env.ChunkPath(ChunkId)
                {
                    Some(RawPath) => NormalizeChunkPath(&RawPath)?,
                    None => PathBuf::from(format!("_unnamed/{:016X}.uasset", Package.Id.Raw())),
                };

                let Bytes = Env.ReadChunk(ChunkId)?;

                let OutPath = Args.Output.join(&RelPath);
                if let Some(Parent) = OutPath.parent()
                {
                    fs::create_dir_all(Parent)?;
                }

                fs::write(&OutPath, Bytes)?;
                UnpackCount += 1;
            }

            println!("Unpacked {} files to {}", UnpackCount, Args.Output.display());
        }
        UnpackFormat::Legacy =>
        {
            todo!()
        }
    }

    Ok(())
}

// TODO: Should we try to handle TOCTOU races?
fn ValidateInputPath(Args: &UnpackArgs) -> Result<()>
{
    if !Args.Input.exists()
    {
        bail!("Cannot extract from '{}': No such file or directory", Args.Input.display());
    }

    if Args.Format == UnpackFormat::Legacy && !Args.Input.is_dir()
    {
        let Hint = "Pass the Paks directory containing .utoc files (including global.utoc)";
        bail!("Legacy extraction requires a directory containing .utoc files. {}", Hint);
    }

    Ok(())
}

fn NormalizeChunkPath(RawPath: &str) -> Result<PathBuf>
{
    let mut Out = PathBuf::with_capacity(RawPath.len());
    let mut bSeenNormalSegment = false;

    for Segment in RawPath.split(['/', '\\'])
    {
        match Segment
        {
            "" | "." =>
            {
                continue;
            }
            ".." =>
            {
                if bSeenNormalSegment
                {
                    bail!("Chunk path contains interior '..': {:?}", RawPath);
                }

                continue; // Skip leading ".." segments (e.g. "../../../")
            }
            _ =>
            {
                if Segment.contains(':')
                {
                    bail!("Chunk path contains invalid character ':': {:?}", RawPath);
                }

                let mut Components = Path::new(Segment).components();
                match (Components.next(), Components.next())
                {
                    (Some(Component::Normal(_)), None) =>
                    {
                        Out.push(Segment);
                        bSeenNormalSegment = true;
                    }
                    _ =>
                    {
                        bail!("Chunk path contains invalid segment '{:?}': {:?}", Segment, RawPath);
                    }
                }
            }
        }
    }

    ensure!(!Out.as_os_str().is_empty(), "Chunk path {:?} normalized to an empty path", RawPath);

    Ok(Out)
}

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{

use rstest::rstest;
use super::*;

#[rstest]
#[case("../../../Game/Content/Foo.uasset", PathBuf::from("Game/Content/Foo.uasset"))]
#[case("../../../../Game/Plugins/DLC/Content/Bar.uasset", PathBuf::from("Game/Plugins/DLC/Content/Bar.uasset"))]
#[case("../Foo.uasset", PathBuf::from("Foo.uasset"))]
#[case("/Foo/Bar.uasset", PathBuf::from("Foo/Bar.uasset"))]
#[case("Foo/Bar.uasset", PathBuf::from("Foo/Bar.uasset"))]
#[case("..\\..\\Game\\Foo.uasset", PathBuf::from("Game/Foo.uasset"))]
fn TestNormalizeChunkPathPositive(#[case] RawPath: &str, #[case] Expected: PathBuf) -> Result<()>
{
    let Actual = NormalizeChunkPath(RawPath)?;
    assert_eq!(Actual, Expected);

    Ok(())
}

#[rstest]
#[case("../../../Game/../Escape.uasset")]
#[case("../../../")]
#[case("../../..")]
#[case("")]
#[case("C:/Windows/Foo.uasset")]
fn TestNormalizeChunkPathNegative(#[case] RawPath: &str) -> Result<()>
{
    let Actual = NormalizeChunkPath(RawPath);
    assert!(Actual.is_err());

    Ok(())
}

} // mod Tests
