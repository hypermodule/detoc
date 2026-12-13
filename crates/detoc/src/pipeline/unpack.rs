use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use anyhow::{Context, Result, bail, ensure};
use fs_err as fs;
use crate::common::{EEngineVersion, EIoChunkType, FIoChunkId, FPackageId};
use crate::container::{FIoStoreContainer, FIoStoreEnvironment};
use crate::conversion::{ConvertPackageToLegacy, FZenPackageContext};
use crate::pipeline::{EOperationStage, FOperationOutcome, IProgressObserver, NormalizeChunkPath, ParallelForEach};

/*
================
Unpack types
================
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EUnpackFormat
{
    Legacy,
    Zen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FUnpackTarget
{
    pub PackageId: FPackageId,
    pub RelPath: PathBuf,
    pub SlashRelPath: String,
    pub ContainerName: String,
}

#[derive(Debug, Clone)]
pub struct FUnpackOptions
{
    pub OutputDir: PathBuf,
    pub EngineVersion: EEngineVersion,
    pub Format: EUnpackFormat,
    pub bDryRun: bool,
    pub bParallel: bool,
}

/*
================
Target discovery
================
*/

pub fn SelectContainers<'a>(
    Env: &'a FIoStoreEnvironment,
    ContainerNames: &[String],
) -> Result<Vec<&'a FIoStoreContainer>>
{
    if ContainerNames.is_empty()
    {
        return Ok(Env.Containers.iter().collect());
    }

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

pub fn CollectUnpackTargets(
    Env: &FIoStoreEnvironment,
    Containers: &[&FIoStoreContainer],
) -> Result<Vec<FUnpackTarget>>
{
    let mut Targets: Vec<FUnpackTarget> = Vec::new();
    let mut Seen: HashSet<FPackageId> = HashSet::new();

    for Container in Containers
    {
        for Package in Container.Packages()
        {
            let RedirectedId = Env.ResolvePackageRedirect(Package.Id);

            // Redirect can yield a package we've already seen
            if !Seen.insert(RedirectedId)
            {
                continue;
            }

            let MainChunkId = FIoChunkId::FromPackageId(RedirectedId, 0, EIoChunkType::ExportBundleData);
            let ChunkPath = Env.ChunkPath(MainChunkId)
                .or_else(|| Env.ChunkPath(FIoChunkId::FromPackageId(Package.Id, 0, EIoChunkType::ExportBundleData)))
                .unwrap_or_else(|| format!("_unnamed/{:016X}.uasset", RedirectedId.Raw()));

            let RelPath = NormalizeChunkPath(&ChunkPath)?;
            let SlashRelPath = RelPath.to_string_lossy().replace('\\', "/");

            let ContainerName = Env.FindChunk(MainChunkId)
                .map_or_else(|| Container.Name.as_str(), |Chunk| Chunk.Container.Name.as_str())
                .to_string();

            Targets.push(FUnpackTarget
            {
                PackageId: RedirectedId,
                RelPath,
                SlashRelPath,
                ContainerName,
            });
        }
    }

    Ok(Targets)
}

/*
================
Unpack execution
================
*/

pub fn ExtractScriptObjects(Env: &FIoStoreEnvironment, OutputDir: &Path, bDryRun: bool) -> Result<()>
{
    let ScriptObjectsBytes = Env.ReadChunk(FIoChunkId::SCRIPT_OBJECTS)
        .context("Failed to read ScriptObjects chunk")?;

    if !bDryRun
    {
        fs::create_dir_all(OutputDir)?;

        let ScriptObjectsPath = OutputDir.join("scriptobjects.bin");
        fs::write(&ScriptObjectsPath, ScriptObjectsBytes)?;
    }

    Ok(())
}

pub fn UnpackTargets(
    Env: &FIoStoreEnvironment,
    Targets: &[FUnpackTarget],
    Options: &FUnpackOptions,
    Observer: &dyn IProgressObserver,
) -> Result<FOperationOutcome>
{
    if Targets.is_empty()
    {
        return Ok(FOperationOutcome::default());
    }

    if Options.Format == EUnpackFormat::Legacy
    {
        ensure!(
            Env.HasChunk(FIoChunkId::SCRIPT_OBJECTS),
            "No ScriptObjects chunk found in environment (required for legacy extraction)"
        );
    }

    let SuccessCount = AtomicUsize::new(0);
    let FailureCount = AtomicUsize::new(0);
    let CancelledFlag = AtomicBool::new(false);

    match Options.Format
    {
        EUnpackFormat::Zen =>
        {
            Observer.OnStage(EOperationStage::Unpacking { Total: Targets.len() });

            ParallelForEach(Options.bParallel, Targets, |Target| {
                if Observer.IsCancelled()
                {
                    CancelledFlag.store(true, Ordering::Relaxed);
                    return;
                }

                match UnpackZenTarget(Env, Target, &Options.OutputDir, Options.bDryRun)
                {
                    Ok(()) => { SuccessCount.fetch_add(1, Ordering::Relaxed); }
                    Err(Error) =>
                    {
                        FailureCount.fetch_add(1, Ordering::Relaxed);
                        Observer.OnItemError(&Target.RelPath, &Error);
                    }
                }

                Observer.OnItemCompleted();
            });
        }
        EUnpackFormat::Legacy =>
        {
            let TargetIds: Vec<FPackageId> = Targets.iter().map(|Target| Target.PackageId).collect();

            Observer.OnStage(EOperationStage::ReadingPackageHeaders);

            let Ctx = if Options.bParallel
            {
                FZenPackageContext::Build(Env, Options.EngineVersion, &TargetIds)?
            }
            else
            {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(1)
                    .build()?
                    .install(|| FZenPackageContext::Build(Env, Options.EngineVersion, &TargetIds))?
            };

            if Observer.IsCancelled()
            {
                return Ok(FOperationOutcome
                {
                    Total: Targets.len(),
                    Succeeded: 0,
                    Failed: 0,
                    bCancelled: true,
                });
            }

            Observer.OnStage(EOperationStage::Unpacking { Total: Targets.len() });

            ParallelForEach(Options.bParallel, Targets, |Target| {
                if Observer.IsCancelled()
                {
                    CancelledFlag.store(true, Ordering::Relaxed);
                    return;
                }

                match UnpackLegacyTarget(&Ctx, Target, &Options.OutputDir, Options.bDryRun)
                {
                    Ok(()) => { SuccessCount.fetch_add(1, Ordering::Relaxed); }
                    Err(Error) =>
                    {
                        FailureCount.fetch_add(1, Ordering::Relaxed);
                        Observer.OnItemError(&Target.RelPath, &Error);
                    }
                }

                Observer.OnItemCompleted();
            });
        }
    }

    Ok(FOperationOutcome
    {
        Total: Targets.len(),
        Succeeded: SuccessCount.load(Ordering::Relaxed),
        Failed: FailureCount.load(Ordering::Relaxed),
        bCancelled: CancelledFlag.load(Ordering::Relaxed) || Observer.IsCancelled(),
    })
}

fn UnpackZenTarget(Env: &FIoStoreEnvironment, Target: &FUnpackTarget, OutputDir: &Path, bDryRun: bool) -> Result<()>
{
    let ChunkId = FIoChunkId::FromPackageId(Target.PackageId, 0, EIoChunkType::ExportBundleData);
    let Bytes = Env.ReadChunk(ChunkId)?;

    if !bDryRun
    {
        let OutPath = OutputDir.join(&Target.RelPath);

        if let Some(Parent) = OutPath.parent() && !Parent.as_os_str().is_empty()
        {
            fs::create_dir_all(Parent)?;
        }

        fs::write(&OutPath, Bytes)?;
    }

    Ok(())
}

fn UnpackLegacyTarget(Ctx: &FZenPackageContext, Target: &FUnpackTarget, OutputDir: &Path, bDryRun: bool) -> Result<()>
{
    let LegacyBundle = ConvertPackageToLegacy(Ctx, Target.PackageId)?;

    if !bDryRun
    {
        let OutPath = OutputDir.join(&Target.RelPath);
        LegacyBundle.WriteToDisk(&OutPath)?;
    }

    Ok(())
}
