use std::cmp;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::io::ErrorKind;
use anyhow::{bail, ensure, Result, Error};
use clap::Args;
use fs_err as fs;
use indicatif::ProgressBar;
use rayon::prelude::*;
use detoc::toc::FIoStoreTocResource;
use detoc::container::{FEmptyPak, FIoStoreWriter};
use detoc::common::{EIoChunkType, EngineVersion, FIoChunkId};
use detoc::conversion::{ConvertLegacyToZen, FConvertedZenPackage, FSerializedAssetBundle};
use crate::common::{EngineVersionParser, MakeProgressBar, MakeSpinner, ParallelForEach, ReplaceExtension};

#[derive(Debug, Args)]
pub struct FPackArgs
{
    /// Input directory containing cooked legacy assets (.uasset + .uexp)
    #[arg(index = 1, value_name = "INPUT_DIR")]
    pub Input: PathBuf,

    /// Target engine version
    #[arg(
        long = "version",
        ignore_case = true,
        required = true,
        value_parser = EngineVersionParser()
    )]
    pub Version: EngineVersion,

    /// Output .utoc file path (matching .ucas and .pak will be created next to it)
    #[arg(short = 'o', long = "output", default_value = "./DetocOutput.utoc")]
    pub Output: PathBuf,

    /// Only pack assets whose relative path contains SUBSTRING
    #[arg(short = 'f', long = "filter", value_name = "SUBSTRING")]
    pub Filters: Vec<String>,
    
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

pub fn Run(Args: &FPackArgs) -> Result<()>
{
    ensure!(Args.Input.is_dir(), "Input path '{}' is not a directory", Args.Input.display());

    let bUtocOutput = Args.Output.extension().is_some_and(|Extension| Extension.eq_ignore_ascii_case("utoc"));
    ensure!(bUtocOutput, "Output path '{}' must have a .utoc extension", Args.Output.display());

    let MountPoint = NormalizeMountPoint(&Args.MountPoint);

    let TargetSpinner = MakeSpinner("Scanning input directory for assets...");
    let Targets = GatherTargets(&Args.Input, &MountPoint, &Args.Filters);
    TargetSpinner.finish_and_clear();

    let Targets = Targets?;
    if Targets.is_empty()
    {
        eprintln!("No matching assets found.");
        return Ok(());
    }

    let mut Writer = if Args.bDryRun
    {
        None
    }
    else
    {
        if let Some(Parent) = Args.Output.parent() && !Parent.as_os_str().is_empty()
        {
            fs::create_dir_all(Parent)?;
        }

        Some(FIoStoreWriter::New(
            &Args.Output,
            Args.Version.TocVersion(),
            Args.Version.ContainerHeaderVersion(),
            &MountPoint,
        )?)
    };

    let Progress = MakeProgressBar(Targets.len());
    let SuccessCount = match (Writer.as_mut(), Args.bNoParallel)
    {
        (None, _) => Ok(RunDryRun(&Targets, Args.Version, !Args.bNoParallel, &Progress)),
        (Some(Writer), true) => RunSequential(&Targets, Args.Version, Writer, &Progress),
        (Some(Writer), false) => RunParallel(&Targets, Args.Version, Writer, &Progress),
    };
    Progress.finish_and_clear();

    let SuccessCount = SuccessCount?;

    if let Some(Writer) = Writer
    {
        let FinalizeSpinner = MakeSpinner("Finalizing container...");
        let FinalizeResult = Writer.Finalize();
        FinalizeSpinner.finish_and_clear();
        FinalizeResult?;

        let PakPath = Args.Output.with_extension("pak");
        if !PakPath.exists()
        {
            FEmptyPak::Write(&PakPath, &MountPoint)?;
        }
    }

    let FailureCount = Targets.len() - SuccessCount;

    if Args.bDryRun
    {
        eprintln!("Dry run: {} packages succeeded ({} failed)", SuccessCount, FailureCount);
    }
    else
    {
        eprintln!("Packed {} packages ({} failed) to {:?}", SuccessCount, FailureCount, Args.Output);
    }

    if FailureCount > 0
    {
        bail!("{} package(s) failed to pack", FailureCount);
    }

    Ok(())
}

/*
================
Target discovery
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
struct FPackTarget
{
    AbsPath: PathBuf,
    RelPath: PathBuf,
    MountedPath: String,
}

fn GatherTargets(InputDir: &Path, MountPoint: &str, Filters: &[String]) -> Result<Vec<FPackTarget>>
{
    let mut Targets: Vec<FPackTarget> = Vec::new();

    let LoweredFilters: Vec<String> = Filters
        .iter()
        .map(|Filter| Filter.replace('\\', "/").to_ascii_lowercase())
        .collect();

    let mut PendingDirs: Vec<PathBuf> = vec![InputDir.to_path_buf()];
    while let Some(Dir) = PendingDirs.pop()
    {
        let ReadDir = fs::read_dir(&Dir)?;
        for Entry in ReadDir
        {
            let Entry = Entry?;
            let AbsPath = Entry.path();

            let FileType = Entry.file_type()?;
            if FileType.is_dir()
            {
                PendingDirs.push(AbsPath);
                continue;
            }
            else if !FileType.is_file()
            {
                continue;
            }

            let bIsAsset = AbsPath
                .extension()
                .is_some_and(|Ext| Ext.eq_ignore_ascii_case("uasset") || Ext.eq_ignore_ascii_case("umap"));

            if !bIsAsset
            {
                continue;
            }

            let RelPath = AbsPath.strip_prefix(InputDir)?.to_path_buf();
            let SlashRelPath = RelPath.to_string_lossy().replace('\\', "/");

            if !LoweredFilters.is_empty()
            {
                let LowerPath = SlashRelPath.to_ascii_lowercase();
                if !LoweredFilters.iter().any(|Pattern| LowerPath.contains(Pattern.as_str()))
                {
                    continue;
                }
            }

            if !AbsPath.with_extension("uexp").is_file()
            {
                continue;
            }

            let MountedPath = format!("{}{}", MountPoint, SlashRelPath);

            Targets.push(FPackTarget { AbsPath, RelPath, MountedPath });
        }
    }

    Targets.sort_by(|A, B| A.MountedPath.cmp(&B.MountedPath));

    Ok(Targets)
}

/*
================
Run methods
================
*/

type SuccessCount = usize;

fn RunDryRun(
    Targets: &[FPackTarget],
    Version: EngineVersion,
    bParallel: bool,
    Progress: &ProgressBar
) -> SuccessCount
{
    let SuccessCount = AtomicUsize::new(0);

    ParallelForEach(bParallel, Targets, |Target| {
        match ConvertTarget(Target, Version)
        {
            Ok(_) =>
            {
                SuccessCount.fetch_add(1, Ordering::Relaxed);
            }
            Err(Error) =>
            {
                Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error));
            }
        }

        Progress.inc(1);
    });

    SuccessCount.load(Ordering::Relaxed)
}

fn RunSequential(
    Targets: &[FPackTarget],
    Version: EngineVersion,
    Writer: &mut FIoStoreWriter,
    Progress: &ProgressBar
) -> Result<SuccessCount>
{
    let mut SuccessCount = 0;

    for Target in Targets
    {
        match ConvertTarget(Target, Version)
        {
            Ok(Item) =>
            {
                WriteConvertedPackage(Writer, Item)?;
                SuccessCount += 1;
            }
            Err(Error) =>
            {
                Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error));
            }
        }

        Progress.inc(1);
    }

    Ok(SuccessCount)
}

fn RunParallel(
    Targets: &[FPackTarget],
    Version: EngineVersion,
    Writer: &mut FIoStoreWriter,
    Progress: &ProgressBar
) -> Result<SuccessCount>
{
    let (Tx, Rx) = mpsc::sync_channel::<FPackedWorkItem>(cmp::max(2, rayon::current_num_threads() * 2));

    let mut SuccessCount = 0;
    let AbortFlag = AtomicBool::new(false);
    let mut WriterError: Option<Error> = None;

    rayon::in_place_scope(|Scope| {
        Scope.spawn(|_| {
            Targets.par_iter().for_each_with(Tx, |WorkerTx, Target| {
                if AbortFlag.load(Ordering::Relaxed)
                {
                    return;
                }

                match ConvertTarget(Target, Version)
                {
                    Ok(Item) =>
                    {
                        let _ = WorkerTx.send(Item);
                    }
                    Err(Error) =>
                    {
                        Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error));
                        Progress.inc(1);
                    }
                }
            });
        });

        for Item in Rx
        {
            if let Err(Error) = WriteConvertedPackage(Writer, Item)
            {
                AbortFlag.store(true, Ordering::Relaxed);
                WriterError = Some(Error);
                break;
            }

            SuccessCount += 1;
            Progress.inc(1);
        }
    });

    if let Some(Error) = WriterError
    {
        return Err(Error);
    }

    Ok(SuccessCount)
}

/*
================
Package processing
================
*/

struct FPackedWorkItem
{
    MountedPath: String,
    Converted: FConvertedZenPackage,
    Ubulk: Option<Vec<u8>>,
    Uptnl: Option<Vec<u8>>,
    Mubulk: Option<Vec<u8>>,
}

fn ConvertTarget(Target: &FPackTarget, Version: EngineVersion) -> Result<FPackedWorkItem>
{
    let Bundle = ReadAssetBundle(&Target.AbsPath)?;
    let Converted = ConvertLegacyToZen(&Bundle, Version.ContainerHeaderVersion(), Version.PackageFileVersion())?;

    Ok(FPackedWorkItem
    {
        MountedPath: Target.MountedPath.clone(),
        Converted,
        Ubulk: Bundle.Ubulk,
        Uptnl: Bundle.Uptnl,
        Mubulk: Bundle.Mubulk,
    })
}

fn ReadAssetBundle(UassetPath: &Path) -> Result<FSerializedAssetBundle>
{
    fn ReadOptionalFile(Path: &Path) -> Result<Option<Vec<u8>>>
    {
        match fs::read(Path)
        {
            Ok(Bytes) => Ok(Some(Bytes)),
            Err(Error) if Error.kind() == ErrorKind::NotFound => Ok(None),
            Err(Error) => Err(Error.into()),
        }
    }

    let Uasset = fs::read(UassetPath)?;
    let Uexp = fs::read(&UassetPath.with_extension("uexp"))?;
    let Ubulk = ReadOptionalFile(&UassetPath.with_extension("ubulk"))?;
    let Uptnl = ReadOptionalFile(&UassetPath.with_extension("uptnl"))?;
    let Mubulk = ReadOptionalFile(&UassetPath.with_extension("m.ubulk"))?;

    Ok(FSerializedAssetBundle { Uasset, Uexp, Ubulk, Uptnl, Mubulk })
}

fn WriteConvertedPackage(Writer: &mut FIoStoreWriter, Item: FPackedWorkItem) -> Result<()>
{
    let PackageId = Item.Converted.PackageId;

    let MainChunkId = FIoChunkId::FromPackageId(PackageId, 0, EIoChunkType::ExportBundleData);
    Writer.WritePackageChunk(
        MainChunkId,
        &Item.Converted.PackageData,
        Item.Converted.StoreEntry,
        Some(&Item.MountedPath)
    )?;

    // For /L10N/<Culture>/ packages
    if let Some(SourcePackageName) = Item.Converted.SourcePackageName.as_deref()
    {
        Writer.AddLocalizedPackage(SourcePackageName);
    }

    let BulkFiles = [
        (Item.Ubulk, EIoChunkType::BulkData, "ubulk"),
        (Item.Uptnl, EIoChunkType::OptionalBulkData, "uptnl"),
        (Item.Mubulk, EIoChunkType::MemoryMappedBulkData, "m.ubulk"),
    ];

    for (OptBytes, ChunkType, Ext) in BulkFiles
    {
        if let Some(Bytes) = OptBytes
        {
            let ChunkId = FIoChunkId::FromPackageId(PackageId, 0, ChunkType);
            let BulkFilePath = ReplaceExtension(&Item.MountedPath, Ext)?;
            Writer.WriteChunk(ChunkId, &Bytes, Some(&BulkFilePath))?;
        }
    }

    Ok(())
}

/*
================
Helpers
================
*/

fn NormalizeMountPoint(MountPoint: &str) -> String
{
    let mut Normalized = MountPoint.replace('\\', "/");

    if !Normalized.is_empty() && !Normalized.ends_with('/')
    {
        Normalized.push('/');
    }

    Normalized
}
