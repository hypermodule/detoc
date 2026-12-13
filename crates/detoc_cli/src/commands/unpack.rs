use std::collections::HashMap;
use std::path::PathBuf;
use anyhow::{Result, bail, ensure};
use clap::{Args, ValueEnum};
use detoc::common::{FGuid, FIoChunkId};
use detoc::container::{FContainerOptions, FIoStoreEnvironment};
use detoc::io::FAesKey;
use detoc::pipeline::{
    CollectUnpackTargets, EUnpackFormat, ExtractScriptObjects, FPathFilter, FUnpackOptions, FUnpackTarget,
    SelectContainers, UnpackTargets,
};
use crate::common::{FCliProgressObserver, FVersionArg, MakeSpinner};

#[derive(Debug, Args)]
pub struct FUnpackArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Input: PathBuf,

    #[command(flatten)]
    pub VersionArg: FVersionArg,

    /// Output format
    #[arg(long = "format", value_enum, default_value_t = EUnpackFormatArg::Legacy)]
    pub Format: EUnpackFormatArg,

    /// Output directory
    #[arg(short = 'o', long = "output", default_value = "./DetocOutput")]
    pub Output: PathBuf,

    /// Only unpack assets whose path contains SUBSTRING (can be specified multiple times)
    #[arg(short = 'f', long = "filter", value_name = "SUBSTRING")]
    pub Filters: Vec<String>,

    /// Only unpack assets belonging to the specified container (can be specified multiple times)
    #[arg(short = 'c', long = "container", value_name = "NAME")]
    pub Containers: Vec<String>,

    /// Run full unpack logic but without writing anything to disk (useful for debugging detoc)
    #[arg(long = "dry-run")]
    pub bDryRun: bool,

    /// Disable parallel unpacking (useful for debugging detoc)
    #[arg(long = "no-parallel")]
    pub bNoParallel: bool,

    /// Also extract ScriptObjects to <output>/scriptobjects.bin
    #[arg(long = "script-objects")]
    pub bScriptObjects: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EUnpackFormatArg
{
    Legacy,
    Zen,
}

impl EUnpackFormatArg
{

fn IntoFormat(self) -> EUnpackFormat
{
    match self
    {
        EUnpackFormatArg::Legacy => EUnpackFormat::Legacy,
        EUnpackFormatArg::Zen => EUnpackFormat::Zen,
    }
}

} // impl EUnpackFormatArg

pub fn Run(Args: &FUnpackArgs, AesKeys: HashMap<FGuid, FAesKey>) -> Result<()>
{
    if !Args.Input.exists()
    {
        bail!("Cannot extract from '{}': No such file or directory", Args.Input.display());
    }

    let Format = Args.Format.IntoFormat();

    if Format == EUnpackFormat::Legacy && !Args.Input.is_dir()
    {
        bail!("For legacy extraction, pass the path of Paks directory containing .utoc files (including global.utoc).");
    }

    let EngineVersion = Args.VersionArg.Version;
    let ContainerOptions = FContainerOptions { AesKeys, ParseContainerHeader: Some(EngineVersion) };

    let Spinner = MakeSpinner("Opening containers...");
    let Env = FIoStoreEnvironment::Open(&Args.Input, &ContainerOptions);
    Spinner.finish_and_clear();

    let Env = Env?;
    ensure!(!Env.Containers.is_empty(), "No .utoc containers found in '{}'", Args.Input.display());

    if Format == EUnpackFormat::Legacy && !Env.HasChunk(FIoChunkId::SCRIPT_OBJECTS)
    {
        bail!("No global.utoc with a ScriptObjects chunk found in '{}'", Args.Input.display());
    }

    let TargetContainers = SelectContainers(&Env, &Args.Containers)?;

    if Args.bScriptObjects
    {
        ExtractScriptObjects(&Env, &Args.Output, Args.bDryRun)?;
    }

    let Filter = FPathFilter::New(&Args.Filters);
    let Targets: Vec<FUnpackTarget> = CollectUnpackTargets(&Env, &TargetContainers)?
        .into_iter()
        .filter(|Target| Filter.Matches(&Target.SlashRelPath))
        .collect();

    if Targets.is_empty()
    {
        eprintln!("No matching assets found");
        return Ok(());
    }

    let Options = FUnpackOptions
    {
        OutputDir: Args.Output.clone(),
        EngineVersion,
        Format,
        bDryRun: Args.bDryRun,
        bParallel: !Args.bNoParallel,
    };

    let Observer = FCliProgressObserver::New();
    let Summary = UnpackTargets(&Env, &Targets, &Options, &Observer);
    Observer.Finish();

    let Summary = Summary?;

    if Args.bDryRun
    {
        eprintln!("Dry run: {} packages succeeded ({} failed)", Summary.Succeeded, Summary.Failed);
    }
    else
    {
        eprintln!("Unpacked {} packages ({} failed) to {:?}", Summary.Succeeded, Summary.Failed, Args.Output);
    }

    if Summary.Failed > 0
    {
        bail!("{} package(s) failed to unpack", Summary.Failed);
    }

    Ok(())
}
