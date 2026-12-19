use std::path::PathBuf;
use anyhow::{Result, bail, ensure};
use clap::{Args, ValueEnum};
use detoc::io::ECompressionMethod;
use detoc::pipeline::{FLegacyAssetInfo, FPackOptions, FPathFilter, PackAssets, FindAssetsToPack};
use detoc::toc::FIoStoreTocResource;
use crate::common::{FCliProgressObserver, FVersionArg, MakeSpinner};

#[derive(Debug, Args)]
pub struct FPackArgs
{
    /// Input directory containing cooked legacy assets (.uasset + .uexp)
    #[arg(index = 1, value_name = "INPUT_DIR")]
    pub Input: PathBuf,

    #[command(flatten)]
    pub VersionArg: FVersionArg,

    /// Output .utoc file path (matching .ucas and .pak will be created next to it)
    #[arg(short = 'o', long = "output", default_value = "./DetocOutput.utoc")]
    pub Output: PathBuf,

    /// Only pack assets whose relative path contains SUBSTRING
    #[arg(short = 'f', long = "filter", value_name = "SUBSTRING")]
    pub Filters: Vec<String>,

    /// Container compression method
    #[arg(short = 'c', long = "compression", ignore_case = true, value_enum, default_value_t = EPackCompression::None)]
    pub CompressionMethod: EPackCompression,
    
    /// Container mount point
    #[arg(long = "mount-point", default_value = FIoStoreTocResource::DEFAULT_MOUNT_POINT)]
    pub MountPoint: String,
    
    /// Run full pack logic but without writing anything to disk (useful for debugging detoc)
    #[arg(long = "dry-run")]
    pub bDryRun: bool,

    /// Disable parallel packing (useful for debugging detoc)
    #[arg(long = "no-parallel")]
    pub bNoParallel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EPackCompression
{
    None,
    Zlib,
    Lz4,
    Oodle,
}

impl EPackCompression
{

fn IntoMethod(self) -> Option<ECompressionMethod>
{
    match self
    {
        EPackCompression::None => None,
        EPackCompression::Zlib => Some(ECompressionMethod::Zlib),
        EPackCompression::Lz4 => Some(ECompressionMethod::LZ4),
        EPackCompression::Oodle => Some(ECompressionMethod::Oodle),
    }
}

} // impl EPackCompression

pub fn Run(Args: &FPackArgs) -> Result<()>
{
    ensure!(Args.Input.is_dir(), "Input path '{}' is not a directory", Args.Input.display());

    let bUtocOutput = Args.Output.extension().is_some_and(|Extension| Extension.eq_ignore_ascii_case("utoc"));
    ensure!(bUtocOutput, "Output path '{}' must have a .utoc extension", Args.Output.display());

    let Spinner = MakeSpinner("Scanning input directory for assets...");
    let ScanResult = FindAssetsToPack(&Args.Input);
    Spinner.finish_and_clear();

    let ScanResult = ScanResult?;

    let Filter = FPathFilter::New(&Args.Filters);
    let Targets: Vec<FLegacyAssetInfo> = ScanResult.Assets
        .into_iter()
        .filter(|Asset| Asset.bHasUexp && Filter.Matches(&Asset.SlashRelPath))
        .collect();

    if Targets.is_empty()
    {
        eprintln!("No matching assets found.");
        return Ok(());
    }

    let Options = FPackOptions
    {
        OutputPath: Args.Output.clone(),
        EngineVersion: Args.VersionArg.Version,
        CompressionMethod: Args.CompressionMethod.IntoMethod(),
        MountPoint: Args.MountPoint.clone(),
        bDryRun: Args.bDryRun,
        bParallel: !Args.bNoParallel,
        bWriteEmptyPak: true,
    };

    let Observer = FCliProgressObserver::New();
    let Summary = PackAssets(&Targets, &Options, &Observer);
    Observer.Finish();

    let Summary = Summary?;

    if Args.bDryRun
    {
        eprintln!("Dry run: {} packages succeeded ({} failed)", Summary.Succeeded, Summary.Failed);
    }
    else
    {
        eprintln!("Packed {} packages ({} failed) to {:?}", Summary.Succeeded, Summary.Failed, Args.Output);
    }

    if Summary.Failed > 0
    {
        bail!("{} package(s) failed to pack", Summary.Failed);
    }

    Ok(())
}
