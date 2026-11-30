use std::fs;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use anyhow::{bail, Result, ensure, Context};
use clap::{Args, ValueEnum};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use rayon::prelude::*;
use indicatif::{ProgressBar, ProgressStyle};
use detoc::common::{EIoChunkType, EngineVersion, FGuid, FIoChunkId, FPackageId};
use detoc::container::{ContainerOptions, FIoStoreEnvironment};
use detoc::conversion::{ConvertPackageToLegacy, FSerializedAssetBundle, FZenPackageContext};
use detoc::io::AesKey;

const ENGINE_VERSIONS: [&str; 8] = ["UE5_0", "UE5_1", "UE5_2", "UE5_3", "UE5_4", "UE5_5", "UE5_6", "UE5_7"];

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

pub fn Run(Args: &UnpackArgs, AesKeys: HashMap<FGuid, AesKey>) -> Result<()>
{
    if !Args.Input.exists()
    {
        bail!("Cannot extract from '{}': No such file or directory", Args.Input.display());
    }

    if Args.Format == UnpackFormat::Legacy && !Args.Input.is_dir()
    {
        bail!("For legacy extraction, pass the path of Paks directory containing .utoc files (including global.utoc).");
    }

    let Options = ContainerOptions { AesKeys, bParseContainerHeader: true };

    let Spinner = MakeSpinner("Opening containers...");
    let EnvResult = FIoStoreEnvironment::Open(&Args.Input, &Options);
    Spinner.finish_and_clear();

    let Env = EnvResult?;
    ensure!(!Env.Containers.is_empty(), "No .utoc containers found in '{}'", Args.Input.display());

    if Args.Format == UnpackFormat::Legacy
    {
        if !Env.HasChunk(FIoChunkId::SCRIPT_OBJECTS)
        {
            bail!("No global.utoc with a ScriptObjects chunk found in '{}'", Args.Input.display());
        }
    }

    if Args.bScriptObjects
    {
        let ScriptObjectsBytes = Env.ReadChunk(FIoChunkId::SCRIPT_OBJECTS)
            .context("Failed to read ScriptObjects chunk")?;

        if !Args.bDryRun
        {
            fs::create_dir_all(&Args.Output)
                .with_context(|| format!("Failed to create directory {}", &Args.Output.display()))?;

            let ScriptObjectsPath = Args.Output.join("scriptobjects.bin");
            fs::write(&ScriptObjectsPath, ScriptObjectsBytes)
                .with_context(|| format!("Failed to write '{}'", ScriptObjectsPath.display()))?;
        }
    }

    let Targets = GatherTargets(&Env, &Args.Filters)?;
    if Targets.is_empty()
    {
        eprintln!("No matching packages found");
        return Ok(());
    }

    let SuccessCount = AtomicUsize::new(0);
    let bParallel = !Args.bNoParallel;

    match Args.Format
    {
        UnpackFormat::Zen =>
        {
            let Progress = MakeProgressBar(Targets.len());

            ParallelForEach(bParallel, &Targets, |Target| {
                match UnpackZenTarget(Args, &Env, Target)
                {
                    Ok(()) => { SuccessCount.fetch_add(1, Ordering::Relaxed); }
                    Err(Error) => Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error)),
                };

                Progress.inc(1);
            });

            Progress.finish_and_clear();
        }
        UnpackFormat::Legacy =>
        {
            let Version = Args.Version.context("--version is required for legacy extraction")?;
            let TargetIds: Vec<FPackageId> = Targets.iter().map(|Target| Target.PackageId).collect();

            let Spinner = MakeSpinner("Reading package headers...");

            let CtxResult = if bParallel
            {
                FZenPackageContext::Build(&Env, Version.PackageFileVersion(), &TargetIds)
            }
            else
            {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(1)
                    .build()?
                    .install(|| FZenPackageContext::Build(&Env, Version.PackageFileVersion(), &TargetIds))
            };

            Spinner.finish_and_clear();

            let Ctx = CtxResult?;

            let Progress = MakeProgressBar(Targets.len());

            ParallelForEach(bParallel, &Targets, |Target| {
                match UnpackLegacyTarget(Args, &Ctx, Target)
                {
                    Ok(()) => { SuccessCount.fetch_add(1, Ordering::Relaxed); }
                    Err(Error) => Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error)),
                };

                Progress.inc(1);
            });

            Progress.finish_and_clear();
        }
    }

    let SuccessCount = SuccessCount.load(Ordering::Relaxed);
    let FailureCount = Targets.len() - SuccessCount;

    if Args.bDryRun
    {
        eprintln!("Dry run: {} packages succeeded ({} failed)", SuccessCount, FailureCount);
    }
    else
    {
        eprintln!("Unpacked {} packages ({} failed) to {:?}", SuccessCount, FailureCount, Args.Output);
    }

    if FailureCount > 0
    {
        bail!("{} package(s) failed to unpack", FailureCount);
    }

    Ok(())
}

fn UnpackZenTarget(Args: &UnpackArgs, Env: &FIoStoreEnvironment, Target: &UnpackTarget) -> Result<()>
{
    let ChunkId = FIoChunkId::FromPackageId(Target.PackageId, 0, EIoChunkType::ExportBundleData);
    let Bytes = Env.ReadChunk(ChunkId)?;

    if !Args.bDryRun
    {
        let OutPath = Args.Output.join(&Target.RelPath);

        if let Some(Parent) = OutPath.parent()
        {
            fs::create_dir_all(Parent)
                .with_context(|| format!("Failed to create directory {}", Parent.display()))?;
        }

        fs::write(&OutPath, Bytes)
            .with_context(|| format!("Failed to write '{}'", OutPath.display()))?;
    }

    Ok(())
}

fn UnpackLegacyTarget(Args: &UnpackArgs, Ctx: &FZenPackageContext, Target: &UnpackTarget) -> Result<()>
{
    let LegacyBundle = ConvertPackageToLegacy(Ctx, Target.PackageId)?;

    if !Args.bDryRun
    {
        let OutPath = Args.Output.join(&Target.RelPath);
        WriteAssetBundle(&OutPath, &LegacyBundle)?;
    }

    Ok(())
}

fn WriteAssetBundle(UassetPath: &Path, Bundle: &FSerializedAssetBundle) -> Result<()>
{
    if let Some(Parent) = UassetPath.parent()
    {
        fs::create_dir_all(Parent)
            .with_context(|| format!("Failed to create directory {}", Parent.display()))?;
    }

    fs::write(UassetPath, &Bundle.Uasset)
        .with_context(|| format!("Failed to write '{}'", UassetPath.display()))?;

    let UexpPath = UassetPath.with_extension("uexp");
    fs::write(&UexpPath, &Bundle.Uexp)
        .with_context(|| format!("Failed to write '{}'", UexpPath.display()))?;

    if let Some(Ubulk) = &Bundle.Ubulk
    {
        let UbulkPath = UassetPath.with_extension("ubulk");
        fs::write(&UbulkPath, Ubulk)
            .with_context(|| format!("Failed to write '{}'", UbulkPath.display()))?;
    }

    if let Some(Uptnl) = &Bundle.Uptnl
    {
        let UptnlPath = UassetPath.with_extension("uptnl");
        fs::write(&UptnlPath, Uptnl)
            .with_context(|| format!("Failed to write '{}'", UptnlPath.display()))?;
    }

    if let Some(Mubulk) = &Bundle.Mubulk
    {
        let MubulkPath = UassetPath.with_extension("m.ubulk");
        fs::write(&MubulkPath, Mubulk)
            .with_context(|| format!("Failed to write '{}'", MubulkPath.display()))?;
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

fn GatherTargets(Env: &FIoStoreEnvironment, Filters: &[String]) -> Result<Vec<UnpackTarget>>
{
    let mut Targets: Vec<UnpackTarget> = Vec::new();

    let LoweredFilters: Vec<String> = Filters
        .iter()
        .map(|Filter| Filter.replace('\\', "/").to_ascii_lowercase())
        .collect();

    let mut Seen: HashSet<FPackageId> = HashSet::new();
    for Package in Env.Packages()
    {
        let RedirectedId = Env.ResolvePackageRedirect(Package.Id);

        // Redirect can yield a package we've already seen
        if !Seen.insert(RedirectedId)
        {
            continue;
        }

        let ChunkPath = Env.ChunkPath(FIoChunkId::FromPackageId(RedirectedId, 0, EIoChunkType::ExportBundleData))
            .or_else(|| Env.ChunkPath(FIoChunkId::FromPackageId(Package.Id, 0, EIoChunkType::ExportBundleData)))
            .unwrap_or_else(|| format!("_unnamed/{:016X}.uasset", RedirectedId.Raw()));

        let RelPath = NormalizeChunkPath(&ChunkPath)?;

        if !LoweredFilters.is_empty()
        {
            let FilterPath = RelPath.to_string_lossy().replace('\\', "/").to_ascii_lowercase();

            if !LoweredFilters.iter().any(|Pattern| FilterPath.contains(Pattern.as_str()))
            {
                continue;
            }
        }

        Targets.push(UnpackTarget { PackageId: RedirectedId, RelPath });
    }

    Ok(Targets)
}

fn ParallelForEach<F, T>(bParallel: bool, Targets: &[T], Work: F)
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

fn MakeSpinner(Message: &str) -> ProgressBar
{
    let Spinner = ProgressBar::new_spinner();
    Spinner.set_style(ProgressStyle::with_template("{spinner:.cyan} {msg}").unwrap());
    Spinner.set_message(Message.to_string());
    Spinner.enable_steady_tick(Duration::from_millis(80));
    Spinner
}

fn MakeProgressBar(Total: usize) -> ProgressBar
{
    const Template: &str = "{spinner:.green} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} ({eta})";

    let Bar = ProgressBar::new(Total as u64);
    Bar.set_style(ProgressStyle::with_template(Template).unwrap().progress_chars("#-"));
    Bar
}

/*
================
UnpackFormat
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UnpackFormat
{
    Legacy,
    Zen,
}

/*
================
UnpackTarget
================
*/

#[derive(Debug)]
struct UnpackTarget
{
    PackageId: FPackageId,
    RelPath: PathBuf,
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
