use std::collections::HashMap;
use std::path::PathBuf;
use anyhow::Result;
use clap::{Args, ValueEnum};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use detoc::common::{EngineVersion, FGuid};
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
    Ok(())
}
