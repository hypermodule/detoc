use anyhow::{Context, Result, bail};
use clap::Args;
use clap::builder::{PossibleValuesParser, TypedValueParser, ValueParser};
use detoc::common::EEngineVersion;
use indicatif::{ProgressBar, ProgressStyle};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use std::time::Duration;

pub const ENGINE_VERSIONS: [&str; 9] = ["UE5_0", "UE5_1", "UE5_2", "UE5_3", "UE5_4", "UE5_5", "UE5_6", "UE5_7", "UE5_8"];

#[derive(Args, Debug)]
pub struct FVersionArg
{
    /// Unreal Engine version
    #[arg(
        long = "version",
        ignore_case = true,
        required = true,
        value_parser = EngineVersionParser()
    )]
    pub Version: EEngineVersion,
}

pub fn EngineVersionParser() -> ValueParser
{
    ValueParser::from(PossibleValuesParser::new(ENGINE_VERSIONS).try_map(|Val| EEngineVersion::FromString(&Val)))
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

pub fn ParallelForEach<F, T>(bParallel: bool, Targets: &[T], Work: F)
where
    F: Fn(&T) + Sync + Send,
    T: Sync,
{
    if bParallel
    {
        Targets.par_iter().for_each(Work);
    }
    else
    {
        Targets.iter().for_each(Work);
    }
}

/*
================
Progress bar
================
*/

pub fn MakeSpinner(Message: &str) -> ProgressBar
{
    let Spinner = ProgressBar::new_spinner();
    Spinner.set_style(ProgressStyle::with_template("{spinner:.cyan} {msg}").unwrap());
    Spinner.set_message(Message.to_string());
    Spinner.enable_steady_tick(Duration::from_millis(80));
    Spinner
}

pub fn MakeProgressBar(Total: usize) -> ProgressBar
{
    const Template: &str = "{spinner:.green} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} ({eta})";

    let Bar = ProgressBar::new(Total as u64);
    Bar.set_style(ProgressStyle::with_template(Template).unwrap().progress_chars("#-"));
    Bar
}
