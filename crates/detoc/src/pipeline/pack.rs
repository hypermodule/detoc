use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use anyhow::{Error, Result, ensure};
use fs_err as fs;
use crate::io::ECompressionMethod;
use crate::common::{EEngineVersion, EIoChunkType, FIoChunkId};
use crate::container::{FEmptyPak, FIoStoreWriter};
use crate::conversion::{ConvertLegacyToZen, FConvertedZenPackage, FSerializedAssetBundle};
use crate::pipeline::{EOperationStage, FOperationOutcome, IProgressObserver, NormalizeMountPoint};
use crate::pipeline::{ParallelForEach, ReplaceExtension};

/*
================
Asset discovery
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FLegacyAssetInfo
{
    pub AbsPath: PathBuf,
    pub RelPath: PathBuf,
    pub SlashRelPath: String,
    pub bHasUexp: bool,
    pub bHasUbulk: bool,
    pub bHasUptnl: bool,
    pub bHasMubulk: bool,
}

impl FLegacyAssetInfo
{

pub fn MountedPath(&self, NormalizedMountPoint: &str) -> String
{
    format!("{}{}", NormalizedMountPoint, self.SlashRelPath)
}

} // impl FPackAsset

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FAssetsToPack
{
    pub Assets: Vec<FLegacyAssetInfo>,
    pub IgnoredFileCount: usize,
}

pub fn FindAssetsToPack(InputDir: &Path) -> Result<FAssetsToPack>
{
    ensure!(InputDir.is_dir(), "Input path '{}' is not a directory", InputDir.display());

    let mut Assets = Vec::new();
    let mut IgnoredFileCount = 0;

    let mut PendingDirs = vec![InputDir.to_path_buf()];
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
                let bIsCompanion = AbsPath
                    .extension()
                    .is_some_and(|Ext| {
                        Ext.eq_ignore_ascii_case("uexp")
                            || Ext.eq_ignore_ascii_case("ubulk")
                            || Ext.eq_ignore_ascii_case("uptnl")
                    });

                if !bIsCompanion
                {
                    IgnoredFileCount += 1;
                }

                continue;
            }

            let RelPath = AbsPath.strip_prefix(InputDir)?.to_path_buf();
            let SlashRelPath = RelPath.to_string_lossy().replace('\\', "/");

            let bHasUexp = AbsPath.with_extension("uexp").is_file();
            let bHasUbulk = AbsPath.with_extension("ubulk").is_file();
            let bHasUptnl = AbsPath.with_extension("uptnl").is_file();
            let bHasMubulk = AbsPath.with_extension("m.ubulk").is_file();

            Assets.push(FLegacyAssetInfo
            {
                AbsPath,
                RelPath,
                SlashRelPath,
                bHasUexp,
                bHasUbulk,
                bHasUptnl,
                bHasMubulk,
            });
        }
    }

    Assets.sort_by(|A, B| A.SlashRelPath.cmp(&B.SlashRelPath));

    Ok(FAssetsToPack { Assets, IgnoredFileCount })
}

/*
================
Packing
================
*/

#[derive(Debug, Clone)]
pub struct FPackOptions
{
    pub OutputPath: PathBuf,
    pub EngineVersion: EEngineVersion,
    pub CompressionMethod: Option<ECompressionMethod>,
    pub MountPoint: String,
    pub bDryRun: bool,
    pub bParallel: bool,
    pub bWriteEmptyPak: bool,
}

pub fn PackAssets(
    Assets: &[FLegacyAssetInfo],
    Options: &FPackOptions,
    Observer: &dyn IProgressObserver,
) -> Result<FOperationOutcome>
{
    let bUtocOutput = Options.OutputPath
        .extension()
        .is_some_and(|Extension| Extension.eq_ignore_ascii_case("utoc"));
    ensure!(bUtocOutput, "Output path '{}' must have a .utoc extension", Options.OutputPath.display());

    if Assets.is_empty()
    {
        return Ok(FOperationOutcome::default());
    }

    let MountPoint = NormalizeMountPoint(&Options.MountPoint);

    let Writer = if Options.bDryRun
    {
        None
    }
    else
    {
        if let Some(Parent) = Options.OutputPath.parent() && !Parent.as_os_str().is_empty()
        {
            fs::create_dir_all(Parent)?;
        }

        Some(FIoStoreWriter::New(
            &Options.OutputPath,
            Options.EngineVersion,
            &MountPoint,
            Options.CompressionMethod,
        )?)
    };

    let SuccessCount = AtomicUsize::new(0);
    let FailureCount = AtomicUsize::new(0);
    let AbortFlag = AtomicBool::new(false);
    let CancelledFlag = AtomicBool::new(false);
    let WriterError: Mutex<Option<Error>> = Mutex::new(None);

    Observer.OnStage(EOperationStage::Packing { Total: Assets.len() });

    ParallelForEach(Options.bParallel, Assets, |Asset| {
        if AbortFlag.load(Ordering::Relaxed)
        {
            return;
        }

        if Observer.IsCancelled()
        {
            CancelledFlag.store(true, Ordering::Relaxed);
            AbortFlag.store(true, Ordering::Relaxed);
            return;
        }

        match ConvertAsset(Asset, Options.EngineVersion)
        {
            Ok((Bundle, Converted)) =>
            {
                if let Some(Writer) = Writer.as_ref()
                {
                    let MountedPath = Asset.MountedPath(&MountPoint);
                    if let Err(Error) = WriteConvertedPackage(Writer, &MountedPath, &Bundle, Converted)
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
                FailureCount.fetch_add(1, Ordering::Relaxed);
                Observer.OnItemError(&Asset.RelPath, &Error);
            }
        }

        Observer.OnItemCompleted();
    });

    if let Some(Error) = WriterError.into_inner()?
    {
        return Err(Error);
    }

    let Succeeded = SuccessCount.load(Ordering::Relaxed);
    let Failed = FailureCount.load(Ordering::Relaxed);
    let bCancelled = CancelledFlag.load(Ordering::Relaxed) || Observer.IsCancelled();

    if bCancelled
    {
        return Ok(FOperationOutcome
        {
            Total: Assets.len(),
            Succeeded,
            Failed,
            bCancelled: true,
        });
    }

    if let Some(Writer) = Writer
    {
        Observer.OnStage(EOperationStage::FinalizingContainer);
        Writer.Finalize()?;

        if Options.bWriteEmptyPak
        {
            let PakPath = Options.OutputPath.with_extension("pak");
            if !PakPath.exists()
            {
                FEmptyPak::Write(&PakPath, &MountPoint)?;
            }
        }
    }

    Ok(FOperationOutcome
    {
        Total: Assets.len(),
        Succeeded,
        Failed,
        bCancelled: false,
    })
}

pub fn WriteConvertedPackage(
    Writer: &FIoStoreWriter,
    MountedPath: &str,
    Bundle: &FSerializedAssetBundle,
    Converted: FConvertedZenPackage,
) -> Result<()>
{
    let MainChunkId = FIoChunkId::FromPackageId(Converted.PackageId, 0, EIoChunkType::ExportBundleData);
    Writer.WritePackageChunk(MainChunkId, &Converted.PackageData, Converted.StoreEntry, Some(MountedPath))?;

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
            let BulkMountedPath = ReplaceExtension(MountedPath, Ext)?;
            Writer.WriteChunk(ChunkId, Bytes, Some(&BulkMountedPath))?;
        }
    }

    Ok(())
}

fn ConvertAsset(
    Asset: &FLegacyAssetInfo,
    EngineVersion: EEngineVersion,
) -> Result<(FSerializedAssetBundle, FConvertedZenPackage)>
{
    let Bundle = FSerializedAssetBundle::ReadFromDisk(&Asset.AbsPath)?;
    let Converted = ConvertLegacyToZen(&Bundle, EngineVersion)?;

    Ok((Bundle, Converted))
}

