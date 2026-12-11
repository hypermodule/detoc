use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::io::ErrorKind;
use anyhow::{bail, ensure, Result, Error};
use clap::{Args, ValueEnum};
use fs_err as fs;
use indicatif::ProgressBar;
use detoc::toc::FIoStoreTocResource;
use detoc::container::{FEmptyPak, FIoStoreWriter};
use detoc::common::{EIoChunkType, EEngineVersion, FIoChunkId};
use detoc::conversion::{ConvertLegacyToZen, FConvertedZenPackage, FSerializedAssetBundle};
use detoc::io::ECompressionMethod;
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
    pub Version: EEngineVersion,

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

    let Writer = if Args.bDryRun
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
            Args.CompressionMethod.IntoMethod()
        )?)
    };

    let Progress = MakeProgressBar(Targets.len());
    let SuccessCount = PackTargets(&Targets, Args.Version, Writer.as_ref(), !Args.bNoParallel, &Progress);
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
Package processing
================
*/

fn PackTargets(
    Targets: &[FPackTarget],
    Version: EEngineVersion,
    Writer: Option<&FIoStoreWriter>,
    bParallel: bool,
    Progress: &ProgressBar,
) -> Result<usize>
{
    let SuccessCount = AtomicUsize::new(0);
    let AbortFlag = AtomicBool::new(false);
    let WriterError: Mutex<Option<Error>> = Mutex::new(None);

    ParallelForEach(bParallel, Targets, |Target| {
        if AbortFlag.load(Ordering::Relaxed)
        {
            return;
        }

        match ConvertTarget(Target, Version)
        {
            Ok((Bundle, Converted)) =>
            {
                if let Some(Writer) = Writer
                {
                    if let Err(Error) = WriteConvertedPackage(Writer, Target, &Bundle, Converted)
                    {
                        AbortFlag.store(true, Ordering::Relaxed);
                        let mut Slot = WriterError.lock().unwrap();
                        if Slot.is_none()
                        {
                            *Slot = Some(Error);
                        }
                        return;
                    }
                }

                SuccessCount.fetch_add(1, Ordering::Relaxed);
            }
            Err(Error) =>
            {
                Progress.println(format!("ERROR {}: {:#}", Target.RelPath.display(), Error));
            }
        }

        Progress.inc(1);
    });

    if let Some(Error) = WriterError.into_inner().unwrap()
    {
        return Err(Error);
    }

    Ok(SuccessCount.load(Ordering::Relaxed))
}

fn ConvertTarget(
    Target: &FPackTarget,
    EngineVersion: EEngineVersion
) -> Result<(FSerializedAssetBundle, FConvertedZenPackage)>
{
    let Bundle = ReadAssetBundle(&Target.AbsPath)?;
    let Converted = ConvertLegacyToZen(&Bundle, EngineVersion)?;

    Ok((Bundle, Converted))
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

fn WriteConvertedPackage(
    Writer: &FIoStoreWriter,
    Target: &FPackTarget,
    Bundle: &FSerializedAssetBundle,
    Converted: FConvertedZenPackage
) -> Result<()>
{
    let MainChunkId = FIoChunkId::FromPackageId(Converted.PackageId, 0, EIoChunkType::ExportBundleData);
    Writer.WritePackageChunk(MainChunkId, &Converted.PackageData, Converted.StoreEntry, Some(&Target.MountedPath))?;

    // For /L10N/<Culture>/ packages
    if let Some(SourcePackageName) = Converted.SourcePackageName.as_deref()
    {
        Writer.AddLocalizedPackage(SourcePackageName);
    }

    let BulkFiles = [
        (&Bundle.Ubulk, EIoChunkType::BulkData, "ubulk"),
        (&Bundle.Uptnl, EIoChunkType::OptionalBulkData, "uptnl"),
        (&Bundle.Mubulk, EIoChunkType::MemoryMappedBulkData, "m.ubulk"),
    ];

    for (OptBytes, ChunkType, Ext) in BulkFiles
    {
        if let Some(Bytes) = OptBytes
        {
            let ChunkId = FIoChunkId::FromPackageId(Converted.PackageId, 0, ChunkType);
            let MountedPath = ReplaceExtension(&Target.MountedPath, Ext)?;
            Writer.WriteChunk(ChunkId, Bytes, Some(&MountedPath))?;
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
