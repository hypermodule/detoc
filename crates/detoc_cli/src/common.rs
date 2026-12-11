use anyhow::{Context, bail, Result};
use clap::builder::{PossibleValuesParser, TypedValueParser, ValueParser};
use detoc::common::EngineVersion;

pub const ENGINE_VERSIONS: [&str; 8] = ["UE5_0", "UE5_1", "UE5_2", "UE5_3", "UE5_4", "UE5_5", "UE5_6", "UE5_7"];

pub fn EngineVersionParser() -> ValueParser
{
    ValueParser::from(
        PossibleValuesParser::new(ENGINE_VERSIONS)
            .try_map(|Val| EngineVersion::FromString(&Val))
    )
}

pub fn ReplaceExtension(SlashPath: &str, NewExt: &str) -> Result<String>
{
    let DotPos = SlashPath.rfind('.')
        .with_context(|| format!("Path '{}' has no extension", SlashPath))?;

    if let Some(LastSlashPos) = SlashPath.rfind('/') && DotPos < LastSlashPos
    {
        bail!("Path '{}' has no file extension", SlashPath);
    }

    Ok(format!("{}.{}", &SlashPath[..DotPos], NewExt))
}
