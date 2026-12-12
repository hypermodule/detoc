use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use fs_err as fs;
use detoc::common::{EIoChunkType, FGuid, FIoChunkId, FPackageId};
use detoc::container::{FContainerOptions, FIoStoreContainer, FIoStoreEnvironment};
use detoc::conversion::{ConvertPackageToLegacy, FSerializedAssetBundle, FZenPackageContext};
use detoc::io::FAesKey;
use crate::common::{FVersionArg, MakeProgressBar, MakeSpinner, ParallelForEach};

#[derive(Debug, Args)]
pub struct FUnpackArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Input: PathBuf,

    #[command(flatten)]
    pub VersionArg: FVersionArg,

    /// Output format
    #[arg(long = "format", value_enum, default_value_t = EUnpackFormat::Legacy)]
    pub Format: EUnpackFormat,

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
pub enum EUnpackFormat
{
    Legacy,
    Zen,
}

pub fn Run(Args: &FUnpackArgs, AesKeys: HashMap<FGuid, FAesKey>) -> Result<()>
{
    if !Args.Input.exists()
    {
        bail!("Cannot extract from '{}': No such file or directory", Args.Input.display());
    }

    if Args.Format == EUnpackFormat::Legacy && !Args.Input.is_dir()
    {
        bail!("For legacy extraction, pass the path of Paks directory containing .utoc files (including global.utoc).");
    }

    let EngineVersion = Args.VersionArg.Version;
    let Options = FContainerOptions { AesKeys, ParseContainerHeader: Some(EngineVersion) };

    let Spinner = MakeSpinner("Opening containers...");
    let EnvResult = FIoStoreEnvironment::Open(&Args.Input, &Options);
    Spinner.finish_and_clear();

    let Env = EnvResult?;
    ensure!(!Env.Containers.is_empty(), "No .utoc containers found in '{}'", Args.Input.display());

    if Args.Format == EUnpackFormat::Legacy
    {
        if !Env.HasChunk(FIoChunkId::SCRIPT_OBJECTS)
        {
            bail!("No global.utoc with a ScriptObjects chunk found in '{}'", Args.Input.display());
        }
    }

    let TargetContainers = if Args.Containers.is_empty()
    {
        Env.Containers.iter().collect()
    }
    else
    {
        GatherTargetContainers(&Env, &Args.Containers)?
    };

    if Args.bScriptObjects
    {
        let ScriptObjectsBytes = Env.ReadChunk(FIoChunkId::SCRIPT_OBJECTS)
            .context("Failed to read ScriptObjects chunk")?;

        if !Args.bDryRun
        {
            fs::create_dir_all(&Args.Output)?;

            let ScriptObjectsPath = Args.Output.join("scriptobjects.bin");
            fs::write(&ScriptObjectsPath, ScriptObjectsBytes)?;
        }
    }

    let Targets = GatherTargets(&Env, &TargetContainers, &Args.Filters)?;
    if Targets.is_empty()
    {
        eprintln!("No matching assets found");
        return Ok(());
    }

    let SuccessCount = AtomicUsize::new(0);
    let bParallel = !Args.bNoParallel;

    match Args.Format
    {
        EUnpackFormat::Zen =>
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
        EUnpackFormat::Legacy =>
        {
            let TargetIds: Vec<FPackageId> = Targets.iter().map(|Target| Target.PackageId).collect();

            let Spinner = MakeSpinner("Reading package headers...");

            let CtxResult = if bParallel
            {
                FZenPackageContext::Build(&Env, EngineVersion, &TargetIds)
            }
            else
            {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(1)
                    .build()?
                    .install(|| FZenPackageContext::Build(&Env, EngineVersion, &TargetIds))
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

/*
================
Target discovery
================
*/

#[derive(Debug)]
struct FUnpackTarget
{
    PackageId: FPackageId,
    RelPath: PathBuf,
}

fn GatherTargetContainers<'a>(
    Env: &'a FIoStoreEnvironment,
    ContainerNames: &[String]
) -> Result<Vec<&'a FIoStoreContainer>>
{
    let mut MatchedNames: HashSet<&'a str> = HashSet::new();
    let mut Missing: Vec<&str> = Vec::new();

    for ContainerName in ContainerNames
    {
        let Stem = match ContainerName.rsplit_once('.')
        {
            Some((Stem, Ext)) if Ext.eq_ignore_ascii_case("utoc") => Stem,
            _ => ContainerName,
        };

        match Env.FindContainer(Stem)
        {
            Some(Container) => { MatchedNames.insert(Container.Name.as_str()); }
            None => { Missing.push(ContainerName.as_str()); }
        }
    }

    if !Missing.is_empty()
    {
        bail!("Container(s) not found: {}", Missing.join(", "));
    }

    Ok(Env.Containers
        .iter()
        .filter(|Container| MatchedNames.contains(Container.Name.as_str()))
        .collect())
}

fn GatherTargets(
    Env: &FIoStoreEnvironment,
    Containers: &[&FIoStoreContainer],
    Filters: &[String],
) -> Result<Vec<FUnpackTarget>>
{
    let mut Targets: Vec<FUnpackTarget> = Vec::new();

    let LoweredFilters: Vec<String> = Filters
        .iter()
        .map(|Filter| Filter.replace('\\', "/").to_ascii_lowercase())
        .collect();

    let mut Seen: HashSet<FPackageId> = HashSet::new();
    for Package in Containers.iter().flat_map(|Container| Container.Packages())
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

        Targets.push(FUnpackTarget { PackageId: RedirectedId, RelPath });
    }

    Ok(Targets)
}

/*
================
Package processing
================
*/

fn UnpackZenTarget(Args: &FUnpackArgs, Env: &FIoStoreEnvironment, Target: &FUnpackTarget) -> Result<()>
{
    let ChunkId = FIoChunkId::FromPackageId(Target.PackageId, 0, EIoChunkType::ExportBundleData);
    let Bytes = Env.ReadChunk(ChunkId)?;

    if !Args.bDryRun
    {
        let OutPath = Args.Output.join(&Target.RelPath);

        if let Some(Parent) = OutPath.parent()
        {
            fs::create_dir_all(Parent)?;
        }

        fs::write(&OutPath, Bytes)?;
    }

    Ok(())
}

fn UnpackLegacyTarget(Args: &FUnpackArgs, Ctx: &FZenPackageContext, Target: &FUnpackTarget) -> Result<()>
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
        fs::create_dir_all(Parent)?;
    }

    fs::write(UassetPath, &Bundle.Uasset)?;

    let UexpPath = UassetPath.with_extension("uexp");
    fs::write(&UexpPath, &Bundle.Uexp)?;

    if let Some(Ubulk) = &Bundle.Ubulk
    {
        let UbulkPath = UassetPath.with_extension("ubulk");
        fs::write(&UbulkPath, Ubulk)?;
    }

    if let Some(Uptnl) = &Bundle.Uptnl
    {
        let UptnlPath = UassetPath.with_extension("uptnl");
        fs::write(&UptnlPath, Uptnl)?;
    }

    if let Some(Mubulk) = &Bundle.Mubulk
    {
        let MubulkPath = UassetPath.with_extension("m.ubulk");
        fs::write(&MubulkPath, Mubulk)?;
    }

    Ok(())
}

/*
================
Helpers
================
*/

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

use super::*;
use rstest::rstest;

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
