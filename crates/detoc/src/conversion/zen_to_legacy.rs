use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;
use anyhow::{bail, Context, Result, ensure};
use fs_err as fs;
use crate::common::{EIoChunkType, FPackageId, FPackageIndex};
use crate::conversion::FZenPackageContext;
use crate::io::FBinaryWriter;
use crate::legacy::{EObjectDataResourceVersion, FGenerationInfo, FLegacyNameMap, FLegacyPackageFileSummary};
use crate::legacy::{FObjectDataResource, FObjectExport, FObjectImport, FLegacyPackageHeader, FMinimalName};
use crate::zen::{EExportCommandType, EExportFilterFlags, EObjectFlags, FExportMapEntry, FExternalDependencyArc};
use crate::zen::{FPackageImportReference, FPackageObjectIndex, FZenPackageHeader};

/*
================
ConvertPackageToLegacy
================
*/

pub fn ConvertPackageToLegacy(Ctx: &FZenPackageContext, PackageId: FPackageId) -> Result<FSerializedAssetBundle>
{
    let ZenHeader = Ctx.Lookup(PackageId)?;
    let LegacyHeader = BuildLegacyHeader(Ctx, ZenHeader)?;
    SerializeAssetBundle(Ctx, PackageId, ZenHeader, &LegacyHeader)
}

/*
================
BuildLegacyHeader
================
*/

fn BuildLegacyHeader(Ctx: &FZenPackageContext, ZenHeader: &FZenPackageHeader) -> Result<FLegacyPackageHeader>
{
    let mut NameMap = FLegacyNameMap::CreateFromNames(ZenHeader.NameMap.CopyRawNames());

    // Must be recorded before any new names are added for reconstructed imports
    let NamesReferencedFromExportDataCount = i32::try_from(NameMap.Num())?;

    let ImportTable = BuildImportTable(Ctx, ZenHeader, &mut NameMap)?;

    let bNeedsToRebuildExportsData = !ZenHeader.ExportBundleHeaders.is_empty();
    let mut Exports = BuildExports(ZenHeader, &ImportTable, &mut NameMap, bNeedsToRebuildExportsData)?;

    let PreloadDependencies = BuildPreloadDependencies(ZenHeader, &mut Exports)?;

    let (DataResourceVersion, DataResources) = BuildDataResources(ZenHeader);

    let DependsMap = vec![Vec::new(); Exports.len()];

    let NameCount = i32::try_from(NameMap.Num())?;
    let Summary = BuildSummary(ZenHeader, &Exports, NameCount, NamesReferencedFromExportDataCount)?;

    Ok(FLegacyPackageHeader
    {
        Summary,
        NameMap,
        Imports: ImportTable.Imports,
        Exports,
        DependsMap,
        PreloadDependencies,
        DataResources,
        DataResourceVersion,
    })
}

/*
================
SerializeAssetBundle
================
*/

fn SerializeAssetBundle(
    Ctx: &FZenPackageContext,
    PackageId: FPackageId,
    ZenHeader: &FZenPackageHeader,
    LegacyHeader: &FLegacyPackageHeader
) -> Result<FSerializedAssetBundle>
{
    // .uasset
    let mut AssetWriter = FBinaryWriter::New();
    LegacyHeader.Write(&mut AssetWriter, Ctx.EngineVersion, Some(ZenHeader.Summary.CookedHeaderSize as usize))?;
    let Uasset = AssetWriter.IntoBytes();

    // .uexp
    let RawPackageBytes = Ctx.ReadPackageChunk(PackageId, EIoChunkType::ExportBundleData)?;
    let bNeedToRebuildExports = !ZenHeader.ExportBundleHeaders.is_empty();
    let mut Uexp = if bNeedToRebuildExports
    {
        RebuildExports(ZenHeader, &LegacyHeader.Exports, &RawPackageBytes)?
    }
    else
    {
        RawPackageBytes[ZenHeader.Summary.HeaderSize as usize..].to_vec()
    };

    let Magic = FLegacyPackageFileSummary::MAGIC.to_le_bytes();
    if !Uexp.ends_with(&Magic)
    {
        Uexp.extend_from_slice(&Magic);
    }

    // .ubulk, .uptnl, .m.ubulk
    let Ubulk = Ctx.TryReadPackageChunk(PackageId, EIoChunkType::BulkData)?;
    let Uptnl = Ctx.TryReadPackageChunk(PackageId, EIoChunkType::OptionalBulkData)?;
    let Mubulk = Ctx.TryReadPackageChunk(PackageId, EIoChunkType::MemoryMappedBulkData)?;

    Ok(FSerializedAssetBundle { Uasset, Uexp, Ubulk, Uptnl, Mubulk })
}

fn RebuildExports(
    ZenHeader: &FZenPackageHeader,
    Exports: &[FObjectExport],
    RawPackageBytes: &[u8]
) -> Result<Vec<u8>>
{
    let mut TotalExportSize = 0;
    for Export in Exports
    {
        TotalExportSize += usize::try_from(Export.SerialSize)?;
    }

    let mut Output = Vec::with_capacity(TotalExportSize + size_of::<u32>()); // Add space for trailing magic
    Output.resize(TotalExportSize, 0);

    let mut EndOfLastBundle = ZenHeader.Summary.HeaderSize as usize;
    for Bundle in &ZenHeader.ExportBundleHeaders
    {
        let mut SourceOffset = ZenHeader.Summary.HeaderSize as usize + Bundle.SerialOffset as usize;

        let FirstEntryIndex = Bundle.FirstEntryIndex as usize;
        let LastEntryIndex = FirstEntryIndex + Bundle.EntryCount as usize;
        for Entry in &ZenHeader.ExportBundleEntries[FirstEntryIndex..LastEntryIndex]
        {
            if Entry.CommandType == EExportCommandType::Serialize
            {
                let Export = &Exports[Entry.LocalExportIndex as usize];
                let DestinationStart = usize::try_from(Export.SerialOffset)?;
                let Size = usize::try_from(Export.SerialSize)?;

                let Source = &RawPackageBytes[SourceOffset..SourceOffset + Size];
                let Destination = &mut Output[DestinationStart..DestinationStart + Size];
                Destination.copy_from_slice(Source);

                SourceOffset += Size;
            }
        }

        EndOfLastBundle = EndOfLastBundle.max(SourceOffset);
    }

    if EndOfLastBundle < RawPackageBytes.len()
    {
        Output.extend_from_slice(&RawPackageBytes[EndOfLastBundle..]);
    }

    Ok(Output)
}

/*
================
BuildImportTable
================
*/

fn BuildImportTable(
    Ctx: &FZenPackageContext,
    ZenHeader: &FZenPackageHeader,
    NameMap: &mut FLegacyNameMap,
) -> Result<FResolvedImportTable>
{
    let mut Builder = FImportTableBuilder::New(Ctx, ZenHeader, NameMap);

    let mut PinnedSlots: Vec<Option<TempIndex>> = vec![None; ZenHeader.ImportMap.len()];
    let mut bHasFailedImportMapEntries = false;
    for (ZenSlot, &Object) in ZenHeader.ImportMap.iter().enumerate()
    {
        if Object.IsNull()
        {
            continue;
        }

        let TempIndex = match Builder.ResolveObject(Object)
        {
            Ok(Index) => Index,
            Err(_) =>
                {
                    bHasFailedImportMapEntries = true;
                    Builder.PushUnknownImport(Object)
                }
        };

        PinnedSlots[ZenSlot] = Some(TempIndex);
    }

    for ZenExport in &ZenHeader.ExportMap
    {
        for Object in [
            ZenExport.ClassIndex,
            ZenExport.SuperIndex,
            ZenExport.TemplateIndex,
            ZenExport.OuterIndex,
        ]
        {
            if Object.IsImport()
            {
                Builder.ResolveObject(Object)?;
            }
        }
    }

    if !bHasFailedImportMapEntries
    {
        Builder.AddPrestreamPackages()?;
    }

    Ok(Builder.Finish(&PinnedSlots))
}

/*
================
BuildExports
================
*/

fn BuildExports(
    ZenHeader: &FZenPackageHeader,
    ImportTable: &FResolvedImportTable,
    NameMap: &mut FLegacyNameMap,
    bNeedToRebuildExports: bool,
) -> Result<Vec<FObjectExport>>
{
    let mut Exports = Vec::with_capacity(ZenHeader.ExportMap.len());

    for ZenExport in &ZenHeader.ExportMap
    {
        let OuterIndex = ImportTable.Resolve(ZenExport.OuterIndex)?;
        let ClassIndex = ImportTable.Resolve(ZenExport.ClassIndex)?;
        let SuperIndex = ImportTable.Resolve(ZenExport.SuperIndex)?;
        let TemplateIndex = ImportTable.Resolve(ZenExport.TemplateIndex)?;

        let ObjectName = NameMap.Store(&ZenHeader.NameMap.Resolve(ZenExport.ObjectName));
        let ObjectFlags = ZenExport.ObjectFlags;

        let SerialSize: i64 = ZenExport.CookedSerialSize.try_into()?;

        let SerialOffset: i64 = if !bNeedToRebuildExports
        {
            ZenExport.CookedSerialOffset.try_into()?
        }
        else
        {
            -1
        };

        let bNotForClient = ZenExport.FilterFlags == EExportFilterFlags::NotForClient;
        let bNotForServer = ZenExport.FilterFlags == EExportFilterFlags::NotForServer;

        let AssetFlags =
            (EObjectFlags::Public as u32) | (EObjectFlags::Standalone as u32) | (EObjectFlags::Transactional as u32);
        let bIsAsset = ZenExport.OuterIndex.IsNull() && (ZenExport.ObjectFlags & AssetFlags) == AssetFlags;

        let bGeneratePublicHash =
            ZenExport.IsPublicExport() && (ZenExport.ObjectFlags & (EObjectFlags::Public as u32)) == 0;

        let FirstExportDependencyIndex = -1;
        let ScriptSerializationStartOffset = 0;
        let ScriptSerializationEndOffset = SerialSize;
        let bIsInheritedInstance = false;
        let bNotAlwaysLoadedForEditorGame = false;

        Exports.push(FObjectExport
        {
            ClassIndex,
            SuperIndex,
            TemplateIndex,
            OuterIndex,
            ObjectName,
            ObjectFlags,
            SerialSize,
            SerialOffset,
            bNotForClient,
            bNotForServer,
            bIsInheritedInstance,
            bNotAlwaysLoadedForEditorGame,
            bIsAsset,
            bGeneratePublicHash,
            FirstExportDependencyIndex,
            ScriptSerializationStartOffset,
            ScriptSerializationEndOffset,
            ..FObjectExport::default()
        })
    }

    if bNeedToRebuildExports
    {
        let mut CurrentOffset = 0;

        for Export in &mut Exports
        {
            Export.SerialOffset = CurrentOffset;
            CurrentOffset += Export.SerialSize;
        }
    }

    Ok(Exports)
}

/*
================
BuildPreloadDependencies
================
*/

fn BuildPreloadDependencies(ZenHeader: &FZenPackageHeader, Exports: &mut [FObjectExport]) -> Result<Vec<FPackageIndex>>
{
    let mut Deps = vec![FStandaloneExportDependencies::default(); Exports.len()];

    if !ZenHeader.DependencyBundleEntries.is_empty() // >= UE 5.3
    {
        ensure!(ZenHeader.DependencyBundleHeaders.len() == Exports.len(), "Expected one DependencyBundleHeader for each export");

        for (Dep, BundleHeader) in Deps.iter_mut().zip(&ZenHeader.DependencyBundleHeaders)
        {
            if BundleHeader.FirstEntryIndex < 0 // It's -1 when export has no dependency bundle entries
            {
                continue;
            }

            let FirstEntryIndex = usize::try_from(BundleHeader.FirstEntryIndex)?;

            // CreateBeforeCreateDependencies
            let LastCreateBeforeCreateIndex = FirstEntryIndex + BundleHeader.CreateBeforeCreateDependencies as usize;
            for BundleEntry in &ZenHeader.DependencyBundleEntries[FirstEntryIndex..LastCreateBeforeCreateIndex]
            {
                Dep.CreateBeforeCreate.push(BundleEntry.LocalImportOrExportIndex);
            }

            // SerializeBeforeCreateDependencies
            let LastSerializeBeforeCreateIndex = LastCreateBeforeCreateIndex + BundleHeader.SerializeBeforeCreateDependencies as usize;
            for BundleEntry in &ZenHeader.DependencyBundleEntries[LastCreateBeforeCreateIndex..LastSerializeBeforeCreateIndex]
            {
                Dep.SerializeBeforeCreate.push(BundleEntry.LocalImportOrExportIndex);
            }

            // CreateBeforeSerializeDependencies
            let LastCreateBeforeSerializeIndex = LastSerializeBeforeCreateIndex + BundleHeader.CreateBeforeSerializeDependencies as usize;
            for BundleEntry in &ZenHeader.DependencyBundleEntries[LastSerializeBeforeCreateIndex..LastCreateBeforeSerializeIndex]
            {
                Dep.CreateBeforeSerialize.push(BundleEntry.LocalImportOrExportIndex);
            }

            // SerializeBeforeSerializeDependencies
            let LastSerializeBeforeSerializeIndex = LastCreateBeforeSerializeIndex + BundleHeader.SerializeBeforeSerializeDependencies as usize;
            for BundleEntry in &ZenHeader.DependencyBundleEntries[LastCreateBeforeSerializeIndex..LastSerializeBeforeSerializeIndex]
            {
                Dep.SerializeBeforeSerialize.push(BundleEntry.LocalImportOrExportIndex);
            }
        }
    }
    else if !ZenHeader.ExportBundleHeaders.is_empty() // < UE 5.3
    {
        for BundleHeader in &ZenHeader.ExportBundleHeaders
        {
            for Index in 1..BundleHeader.EntryCount
            {
                let FromBundleEntryIndex = BundleHeader.FirstEntryIndex + Index - 1;
                let FromBundleEntry = ZenHeader.ExportBundleEntries[FromBundleEntryIndex as usize];

                let ToBundleEntryIndex = BundleHeader.FirstEntryIndex + Index;
                let ToBundleEntry = ZenHeader.ExportBundleEntries[ToBundleEntryIndex as usize];

                let FromIndex = FPackageIndex::Export(FromBundleEntry.LocalExportIndex);
                let FromCmd = FromBundleEntry.CommandType;

                let ToExportIndex = ToBundleEntry.LocalExportIndex;
                let ToCmd = ToBundleEntry.CommandType;

                AddDependency(&mut Deps, FromIndex, ToExportIndex, FromCmd, ToCmd)?;
            }
        }

        for InternalArc in &ZenHeader.InternalDependencyArcs
        {
            let FromExportBundleIndex = usize::try_from(InternalArc.FromExportBundleIndex)?;
            let FromExportBundle = ZenHeader.ExportBundleHeaders[FromExportBundleIndex];
            let FromExportBundleLastEntryIndex = FromExportBundle.FirstEntryIndex + FromExportBundle.EntryCount - 1;
            let FromExportBundleLastEntry = ZenHeader.ExportBundleEntries[FromExportBundleLastEntryIndex as usize];

            let FromExportIndex = FPackageIndex::Export(FromExportBundleLastEntry.LocalExportIndex);
            let FromCmd = FromExportBundleLastEntry.CommandType;

            let ToExportBundleIndex = usize::try_from(InternalArc.ToExportBundleIndex)?;
            let ToExportBundle = ZenHeader.ExportBundleHeaders[ToExportBundleIndex];
            let ToExportBundleFirstEntry = ZenHeader.ExportBundleEntries[ToExportBundle.FirstEntryIndex as usize];

            let ToExportIndex = ToExportBundleFirstEntry.LocalExportIndex;
            let ToCmd = ToExportBundleFirstEntry.CommandType;

            AddDependency(&mut Deps, FromExportIndex, ToExportIndex, FromCmd, ToCmd)?;
        }

        let AllExternalArcs: Vec<&FExternalDependencyArc> = ZenHeader.ExternalPackageDependencies
            .iter()
            .flat_map(|ExternalDep| ExternalDep.ExternalDependencyArcs.iter())
            .collect();

        for ExternalArc in AllExternalArcs
        {
            let ToExportBundleIndex = usize::try_from(ExternalArc.ToExportBundleIndex)?;
            let ToExportBundle = ZenHeader.ExportBundleHeaders[ToExportBundleIndex];
            let ToExportBundleEntry = ZenHeader.ExportBundleEntries[ToExportBundle.FirstEntryIndex as usize];
            let ToExportIndex = ToExportBundleEntry.LocalExportIndex;
            let ToCmd = ToExportBundleEntry.CommandType;

            let FromImportIndex = FPackageIndex::Import(u32::try_from(ExternalArc.FromImportIndex)?);
            let FromCmd = ExternalArc.FromCommandType;

            AddDependency(&mut Deps, FromImportIndex, ToExportIndex, FromCmd, ToCmd)?;
        }
    }

    let mut PreloadDependencies = Vec::new();

    for (ExportIndex, Export) in Exports.iter_mut().enumerate()
    {
        let ExportDeps = &mut Deps[ExportIndex];

        // Ensure that Outer is a CreateBeforeCreate dependency
        if !Export.OuterIndex.IsNull() && !ExportDeps.CreateBeforeCreate.contains(&Export.OuterIndex)
        {
            ExportDeps.CreateBeforeCreate.push(Export.OuterIndex);
        }

        // Ensure that Super is a CreateBeforeCreate dependency
        if !Export.SuperIndex.IsNull() && !ExportDeps.CreateBeforeCreate.contains(&Export.SuperIndex)
        {
            ExportDeps.CreateBeforeCreate.push(Export.SuperIndex);
        }

        // Ensure that Class is a SerializeBeforeCreate dependency
        if !Export.ClassIndex.IsNull() && !ExportDeps.SerializeBeforeCreate.contains(&Export.ClassIndex)
        {
            ExportDeps.SerializeBeforeCreate.push(Export.ClassIndex);
        }

        // Ensure that Template is a SerializeBeforeCreate dependency
        if !Export.TemplateIndex.IsNull() && !ExportDeps.SerializeBeforeCreate.contains(&Export.TemplateIndex)
        {
            ExportDeps.SerializeBeforeCreate.push(Export.TemplateIndex);
        }

        // If all dependencies are empty, skip this export
        if ExportDeps.CreateBeforeCreate.is_empty() &&
            ExportDeps.SerializeBeforeCreate.is_empty() &&
            ExportDeps.CreateBeforeSerialize.is_empty() &&
            ExportDeps.SerializeBeforeSerialize.is_empty()
        {
            Export.FirstExportDependencyIndex = -1;
            Export.SerializeBeforeSerializeDependencies = 0;
            Export.CreateBeforeSerializeDependencies = 0;
            Export.SerializeBeforeCreateDependencies = 0;
            Export.CreateBeforeCreateDependencies = 0;
            continue;
        }

        Export.FirstExportDependencyIndex = i32::try_from(PreloadDependencies.len())?;
        Export.SerializeBeforeSerializeDependencies = i32::try_from(ExportDeps.SerializeBeforeSerialize.len())?;
        Export.CreateBeforeSerializeDependencies = i32::try_from(ExportDeps.CreateBeforeSerialize.len())?;
        Export.SerializeBeforeCreateDependencies = i32::try_from(ExportDeps.SerializeBeforeCreate.len())?;
        Export.CreateBeforeCreateDependencies = i32::try_from(ExportDeps.CreateBeforeCreate.len())?;

        PreloadDependencies.append(&mut ExportDeps.SerializeBeforeSerialize);
        PreloadDependencies.append(&mut ExportDeps.CreateBeforeSerialize);
        PreloadDependencies.append(&mut ExportDeps.SerializeBeforeCreate);
        PreloadDependencies.append(&mut ExportDeps.CreateBeforeCreate);
    }

    Ok(PreloadDependencies)
}

/*
================
BuildDataResources
================
*/

fn BuildDataResources(ZenHeader: &FZenPackageHeader) -> (Option<EObjectDataResourceVersion>, Vec<FObjectDataResource>)
{
    let DataResourceVersion = if ZenHeader.BulkData.is_empty()
    {
        None
    }
    else if ZenHeader.BulkData.iter().any(|Entry| Entry.CookedIndex != 0)
    {
        Some(EObjectDataResourceVersion::AddedCookedIndex)
    }
    else
    {
        Some(EObjectDataResourceVersion::Initial)
    };

    let DataResources: Vec<FObjectDataResource> = ZenHeader.BulkData
        .iter()
        .map(|Entry| FObjectDataResource
        {
            Flags: 0,
            CookedIndex: Entry.CookedIndex,
            SerialOffset: Entry.SerialOffset,
            DuplicateSerialOffset: Entry.DuplicateSerialOffset,
            SerialSize: Entry.SerialSize,
            RawSize: Entry.SerialSize,
            OuterIndex: FPackageIndex::Null,
            LegacyBulkDataFlags: Entry.Flags,
        })
        .collect();

    (DataResourceVersion, DataResources)
}

/*
================
BuildSummary
================
*/

fn BuildSummary(
    ZenHeader: &FZenPackageHeader,
    Exports: &[FObjectExport],
    NameCount: i32,
    NamesReferencedFromExportDataCount: i32
) -> Result<FLegacyPackageFileSummary>
{
    let mut Summary = FLegacyPackageFileSummary::default();

    Summary.PackageName = ZenHeader.PackageName().into_owned();
    Summary.PackageFlags = ZenHeader.Summary.PackageFlags;
    Summary.NamesReferencedFromExportDataCount = NamesReferencedFromExportDataCount;

    let ExportCount = i32::try_from(Exports.len())?;
    Summary.PackageGenerations = vec![FGenerationInfo { ExportCount, NameCount }];

    Summary.VersioningInfo.PackageFileVersion = ZenHeader.VersioningInfo.PackageFileVersion;
    Summary.VersioningInfo.LicenseeVersion = ZenHeader.VersioningInfo.LicenseeVersion;
    Summary.VersioningInfo.CustomVersions = ZenHeader.VersioningInfo.CustomVersions.clone();
    Summary.VersioningInfo.bIsUnversioned = ZenHeader.bIsUnversioned;

    Summary.BulkDataStartOffset = Exports
        .iter()
        .map(|Export| Export.SerialOffset + Export.SerialSize)
        .max()
        .unwrap_or(0);

    Summary.PayloadTocOffset = -1;

    Ok(Summary)
}

/*
================
FSerializedAssetBundle
================
*/

pub struct FSerializedAssetBundle
{
    pub Uasset: Vec<u8>,
    pub Uexp: Vec<u8>,
    pub Ubulk: Option<Vec<u8>>,
    pub Uptnl: Option<Vec<u8>>,
    pub Mubulk: Option<Vec<u8>>,
}

impl FSerializedAssetBundle
{

pub fn ReadFromDisk(UassetPath: &Path) -> Result<Self>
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
    let Uexp = fs::read(UassetPath.with_extension("uexp"))?;
    let Ubulk = ReadOptionalFile(&UassetPath.with_extension("ubulk"))?;
    let Uptnl = ReadOptionalFile(&UassetPath.with_extension("uptnl"))?;
    let Mubulk = ReadOptionalFile(&UassetPath.with_extension("m.ubulk"))?;

    Ok(Self { Uasset, Uexp, Ubulk, Uptnl, Mubulk })
}

pub fn WriteToDisk(&self, UassetPath: &Path) -> Result<()>
{
    if let Some(Parent) = UassetPath.parent() && !Parent.as_os_str().is_empty()
    {
        fs::create_dir_all(Parent)?;
    }

    fs::write(UassetPath, &self.Uasset)?;

    let UexpPath = UassetPath.with_extension("uexp");
    fs::write(&UexpPath, &self.Uexp)?;

    if let Some(Ubulk) = &self.Ubulk
    {
        let UbulkPath = UassetPath.with_extension("ubulk");
        fs::write(&UbulkPath, Ubulk)?;
    }

    if let Some(Uptnl) = &self.Uptnl
    {
        let UptnlPath = UassetPath.with_extension("uptnl");
        fs::write(&UptnlPath, Uptnl)?;
    }

    if let Some(Mubulk) = &self.Mubulk
    {
        let MubulkPath = UassetPath.with_extension("m.ubulk");
        fs::write(&MubulkPath, Mubulk)?;
    }

    Ok(())
}

} // impl FSerializedAssetBundle

/*
================
FStandaloneExportDependencies
================
*/

#[derive(Debug, Clone, Default)]
struct FStandaloneExportDependencies
{
    SerializeBeforeSerialize: Vec<FPackageIndex>,
    CreateBeforeSerialize: Vec<FPackageIndex>,
    SerializeBeforeCreate: Vec<FPackageIndex>,
    CreateBeforeCreate: Vec<FPackageIndex>,
}

fn AddDependency(
    Deps: &mut [FStandaloneExportDependencies],
    FromIndex: FPackageIndex,
    ToExportIndex: u32,
    FromCmd: EExportCommandType,
    ToCmd: EExportCommandType,
) -> Result<()>
{
    use EExportCommandType::*;

    if let FPackageIndex::Export(FromExportIndex) = FromIndex && FromExportIndex == ToExportIndex
    {
        if FromCmd != Create || ToCmd != Serialize
        {
            bail!("Invalid export bundle composition (Export={:?}, FromCmd={:?}, ToCmd={:?})", ToExportIndex, FromCmd, ToCmd);
        }
    }
    else if ToCmd == Create
    {
        if FromCmd == Create // CreateBeforeCreate
        {
            Deps[ToExportIndex as usize].CreateBeforeCreate.push(FromIndex);
        }
        else if FromCmd == Serialize // SerializeBeforeCreate
        {
            Deps[ToExportIndex as usize].SerializeBeforeCreate.push(FromIndex);
        }
    }
    else if ToCmd == Serialize
    {
        if FromCmd == Create // CreateBeforeSerialize
        {
            Deps[ToExportIndex as usize].CreateBeforeSerialize.push(FromIndex);
        }
        else if FromCmd == Serialize // SerializeBeforeSerialize
        {
            Deps[ToExportIndex as usize].SerializeBeforeSerialize.push(FromIndex);
        }
    }

    Ok(())
}

/*
================
FResolvedImportTable
================
*/

struct FResolvedImportTable
{
    Imports: Vec<FObjectImport>,
    Lookup: HashMap<FPackageObjectIndex, FPackageIndex>,
}

impl FResolvedImportTable
{

fn Resolve(&self, Object: FPackageObjectIndex) -> Result<FPackageIndex>
{
    if Object.IsNull()
    {
        Ok(FPackageIndex::Null)
    }
    else if let Some(Index) = Object.ToExport()
    {
        Ok(FPackageIndex::Export(Index))
    }
    else
    {
        self.Lookup.get(&Object).copied().with_context(|| format!("Unresolved FPackageObjectIndex {:?}", Object))
    }
}

} // impl FResolvedImportTable

/*
================
FTempImport
================
*/

const CORE_OBJECT_PACKAGE_NAME: &str = "/Script/CoreUObject";
const PACKAGE_CLASS_NAME: &str = "Package";
const CLASS_CLASS_NAME: &str = "Class";
const OBJECT_CLASS_NAME: &str = "Object";
const PRESTREAM_PACKAGE_CLASS_NAME: &str = "PrestreamPackage";

type TempIndex = usize;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
struct FTempImport
{
    ClassPackage: FMinimalName,
    ClassName: FMinimalName,
    ObjectName: FMinimalName,
    OuterIndex: Option<TempIndex>,
}

impl FTempImport
{

fn New(
    NameMap: &mut FLegacyNameMap,
    ClassPackage: &str,
    ClassName: &str,
    ObjectName: &str,
    OuterIndex: Option<TempIndex>,
) -> Self
{
    let ClassPackage = NameMap.Store(ClassPackage);
    let ClassName = NameMap.Store(ClassName);
    let ObjectName = NameMap.Store(ObjectName);

    Self { ClassPackage, ClassName, ObjectName, OuterIndex }
}

fn UnknownPackage(NameMap: &mut FLegacyNameMap) -> Self
{
    Self::New(NameMap, CORE_OBJECT_PACKAGE_NAME, PACKAGE_CLASS_NAME, "/Engine/UnknownPackage", None)
}

fn Prestream(NameMap: &mut FLegacyNameMap, PackageName: &str) -> Self
{
    Self::New(NameMap, CORE_OBJECT_PACKAGE_NAME, PRESTREAM_PACKAGE_CLASS_NAME, PackageName, None)
}

fn ToObjectImport(&self, ToPackageIndex: impl Fn(TempIndex) -> FPackageIndex) -> FObjectImport
{
    FObjectImport
    {
        ClassPackage: self.ClassPackage,
        ClassName: self.ClassName,
        OuterIndex: self.OuterIndex.map_or(FPackageIndex::Null, ToPackageIndex),
        ObjectName: self.ObjectName,
        bIsOptional: false,
        PackageName: self.ObjectName,
    }
}

} // impl FTempImport

/*
================
FImportTableBuilder
================
*/

struct FImportTableBuilder<'a>
{
    Ctx: &'a FZenPackageContext<'a>,
    ZenHeader: &'a FZenPackageHeader,
    NameMap: &'a mut FLegacyNameMap,
    Entries: Vec<FTempImport>,
    EntryLookup: HashMap<FTempImport, TempIndex>,
    ZenLookup: HashMap<FPackageObjectIndex, TempIndex>,
}

impl<'a> FImportTableBuilder<'a>
{

fn New(Ctx: &'a FZenPackageContext<'a>, ZenHeader: &'a FZenPackageHeader, NameMap: &'a mut FLegacyNameMap) -> Self
{
    Self
    {
        Ctx,
        ZenHeader,
        NameMap,
        Entries: Vec::new(),
        EntryLookup: HashMap::new(),
        ZenLookup: HashMap::new(),
    }
}

fn Push(&mut self, Entry: FTempImport) -> TempIndex
{
    self.Entries.push(Entry);
    self.Entries.len() - 1
}

fn ResolveObject(&mut self, Object: FPackageObjectIndex) -> Result<TempIndex>
{
    if let Some(&Existing) = self.ZenLookup.get(&Object)
    {
        return Ok(Existing);
    }

    let Resolved = ResolveZenObject(self.Ctx, self.ZenHeader, Object)?;
    let Index = self.FindOrAdd(&Resolved);
    self.ZenLookup.insert(Object, Index);
    Ok(Index)
}

fn FindOrAdd(&mut self, ZenImport: &FResolvedZenImport) -> TempIndex
{
    let OuterIndex = ZenImport.Outer.as_deref().map(|Outer| self.FindOrAdd(Outer));

    let Entry = FTempImport::New(
        self.NameMap,
        &ZenImport.ClassPackage,
        &ZenImport.ClassName,
        &ZenImport.ObjectName,
        OuterIndex
    );

    if let Some(&Existing) = self.EntryLookup.get(&Entry)
    {
        return Existing;
    }

    let Index = self.Push(Entry);
    self.EntryLookup.insert(Entry, Index);
    Index
}

fn PushUnknownImport(&mut self, Object: FPackageObjectIndex) -> TempIndex
{
    let Package = FTempImport::UnknownPackage(self.NameMap);
    let PackageIndex = self.Push(Package);

    let Export = FTempImport::New(
        self.NameMap,
        CORE_OBJECT_PACKAGE_NAME,
        OBJECT_CLASS_NAME,
        "UnknownExport",
        Some(PackageIndex)
    );

    let Index = self.Push(Export);
    self.ZenLookup.insert(Object, Index);
    Index
}

fn AddPrestreamPackages(&mut self) -> Result<()>
{
    let mut ImportedPackageIds = HashSet::new();
    for Entry in &self.Entries
    {
        if Entry.OuterIndex.is_some() { continue };
        let ObjectName = self.NameMap.Resolve(Entry.ObjectName)?;
        if ObjectName.starts_with("/Script/") { continue };
        ImportedPackageIds.insert(FPackageId::FromName(ObjectName.as_ref()));
    }

    for &PackageId in &self.ZenHeader.ImportedPackages
    {
        if !ImportedPackageIds.insert(PackageId) { continue };
        let Some(TargetHeader) = self.Ctx.TryLookup(PackageId) else { continue };

        let Prestream = FTempImport::Prestream(self.NameMap, &TargetHeader.PackageName());
        self.Push(Prestream);
    }

    Ok(())
}

fn Finish(self, PinnedSlots: &[Option<TempIndex>]) -> FResolvedImportTable
{
    // a) Layout: final slot -> temp index
    let mut IsPinned = vec![false; self.Entries.len()];
    for &TempIndex in PinnedSlots.iter().flatten()
    {
        IsPinned[TempIndex] = true;
    }

    let mut Unpinned = (0..self.Entries.len()).filter(|&TempIndex| !IsPinned[TempIndex]);
    let mut Layout: Vec<Option<TempIndex>> = PinnedSlots.iter().map(|Slot| Slot.or_else(|| Unpinned.next())).collect();
    Layout.extend(Unpinned.map(Some));

    // b) Inverse: temp index -> final slot
    let mut TempToFinal = vec![None; self.Entries.len()];
    for (FinalSlot, &Slot) in Layout.iter().enumerate()
    {
        if let Some(TempIndex) = Slot
        {
            TempToFinal[TempIndex].get_or_insert(FinalSlot);
        }
    }

    let ToPackageIndex = |Index: TempIndex|
    {
        let FinalSlot = TempToFinal[Index].expect("corrupted import slot translation");
        FPackageIndex::Import(FinalSlot as u32)
    };

    // c) Materialize imports and remap ZenLookup
    let Imports = Layout
        .iter()
        .map(|&Slot| match Slot
        {
            Some(TempIndex) => self.Entries[TempIndex].ToObjectImport(&ToPackageIndex),
            None => FTempImport::UnknownPackage(self.NameMap).ToObjectImport(&ToPackageIndex),
        })
        .collect();

    let Lookup = self.ZenLookup
        .into_iter()
        .map(|(Object, TempIndex)| (Object, ToPackageIndex(TempIndex)))
        .collect();

    FResolvedImportTable { Imports, Lookup }
}

} // impl FImportTableBuilder

/*
================
FResolvedZenImport
================
*/

#[derive(Debug)]
struct FResolvedZenImport
{
    ClassPackage: Cow<'static, str>,
    ClassName: Cow<'static, str>,
    ObjectName: String,
    Outer: Option<Box<FResolvedZenImport>>,
}

impl FResolvedZenImport
{

fn Package(ObjectName: impl Into<String>) -> Self
{
    Self
    {
        ClassPackage: Cow::Borrowed(CORE_OBJECT_PACKAGE_NAME),
        ClassName: Cow::Borrowed(PACKAGE_CLASS_NAME),
        ObjectName: ObjectName.into(),
        Outer: None,
    }
}

fn Native(ClassName: &'static str, ObjectName: impl Into<String>, Outer: Self) -> Self
{
    Self
    {
        ClassPackage: Cow::Borrowed(CORE_OBJECT_PACKAGE_NAME),
        ClassName: Cow::Borrowed(ClassName),
        ObjectName: ObjectName.into(),
        Outer: Some(Box::new(Outer)),
    }
}

fn WithClass(Class: Self, ObjectName: impl Into<String>, Outer: Self) -> Result<Self>
{
    let ClassPackage = Class.Outer
        .with_context(|| format!("Expected class '{}' to have an outer UPackage", Class.ObjectName))?;

    ensure!(
        ClassPackage.Outer.is_none(),
        "Expected outer of class '{}' to be a top-level UPackage but got {:?}",
        Class.ObjectName, ClassPackage
    );

    Ok(Self
    {
        ClassPackage: Cow::Owned(ClassPackage.ObjectName),
        ClassName: Cow::Owned(Class.ObjectName),
        ObjectName: ObjectName.into(),
        Outer: Some(Box::new(Outer)),
    })
}

} // impl FResolvedZenImport

fn ResolveZenObject(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Index: FPackageObjectIndex,
) -> Result<FResolvedZenImport>
{
    if Index.IsScriptImport()
    {
        ResolveScriptImport(Ctx, Index)
    }
    else if let Some(Ref) = Index.ToPackageImportRef()
    {
        ResolvePackageImport(Ctx, Header, Ref)
    }
    else if let Some(ExportIndex) = Index.ToExport()
    {
        let Export = Header.ExportMap
            .get(ExportIndex as usize)
            .with_context(|| format!("Export index {} out of bounds in {}", ExportIndex, Header.PackageName()))?;

        ResolvePackageExport(Ctx, Header, Export)
    }
    else if Index.IsNull()
    {
        bail!("Unexpected Null FPackageObjectIndex in package {}", Header.PackageName())
    }
    else
    {
        bail!("Unknown FPackageObjectIndex type for raw value 0x{:016X} in package {}", Index.ToRaw(), Header.PackageName())
    }
}

fn ResolveScriptImport(Ctx: &FZenPackageContext, Index: FPackageObjectIndex) -> Result<FResolvedZenImport>
{
    let ScriptObj = Ctx.FindScriptObject(Index)?;
    let ObjectName = Ctx.ResolveScriptObjectName(ScriptObj.ObjectName);

    if ScriptObj.OuterIndex.IsNull()
    {
        return Ok(FResolvedZenImport::Package(ObjectName));
    }

    let Outer = ResolveScriptImport(Ctx, ScriptObj.OuterIndex)?;

    if Ctx.IsScriptObjectClass(Index)
    {
        return Ok(FResolvedZenImport::Native(CLASS_CLASS_NAME, ObjectName, Outer));
    }

    if Outer.Outer.is_none() && ObjectName.starts_with("Default__") && !ScriptObj.CdoClassIndex.IsNull() // CDO
    {
        let Class = ResolveScriptImport(Ctx, ScriptObj.CdoClassIndex)?;
        return FResolvedZenImport::WithClass(Class, ObjectName, Outer);
    }

    // Fallback
    Ok(FResolvedZenImport::Native(OBJECT_CLASS_NAME, ObjectName, Outer))
}

fn ResolvePackageImport(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Ref: FPackageImportReference
) -> Result<FResolvedZenImport>
{
    let ImportedPackageIndex = Ref.ImportedPackageIndex() as usize;
    let &TargetPackageId = Header.ImportedPackages
        .get(ImportedPackageIndex)
        .with_context(|| format!("ImportedPackageIndex {} out of bounds", ImportedPackageIndex))?;

    let ImportedPublicExportHashIndex = Ref.ImportedPublicExportHashIndex() as usize;
    let &PublicExportHash = Header.ImportedPublicExportHashes
        .get(ImportedPublicExportHashIndex)
        .with_context(|| format!("ImportedPublicExportHashIndex {} out of bounds", ImportedPublicExportHashIndex))?;

    let TargetHeader = Ctx.Lookup(TargetPackageId)?;

    if !Header.ImportedPackageNames.is_empty()
    {
        let ExpectedName = Header.ImportedPackageNames
            .get(ImportedPackageIndex)
            .with_context(|| format!("ImportedPackageIndex {} out of bounds for ImportedPackageNames", ImportedPackageIndex))?;

        let ActualName = TargetHeader.PackageName();

        ensure!(
            ExpectedName == ActualName.as_ref(),
            "Imported package name mismatch in {}: expected {}, got {}",
            Header.PackageName(), ExpectedName, ActualName
        );
    }

    let Target = TargetHeader.ExportMap
        .iter()
        .find(|Export| Export.IsPublicExport() && Export.PublicExportHash == PublicExportHash)
        .with_context(|| format!("PublicExportHash 0x{:016X} not found in package {:?}", PublicExportHash, TargetHeader.PackageName()))?;

    ResolvePackageExport(Ctx, TargetHeader, Target)
}

fn ResolvePackageExport(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Export: &FExportMapEntry
) -> Result<FResolvedZenImport>
{
    let ExportName = Header.NameMap.Resolve(Export.ObjectName).into_owned();
    let ResolvedClass = ResolveZenObject(Ctx, Header, Export.ClassIndex)?;

    let ResolvedOuter = if Export.OuterIndex.IsNull()
    {
        FResolvedZenImport::Package(Header.PackageName())
    }
    else
    {
        ResolveZenObject(Ctx, Header, Export.OuterIndex)?
    };

    FResolvedZenImport::WithClass(ResolvedClass, &ExportName, ResolvedOuter)
        .with_context(|| format!("Failed to resolve export '{}' in {}", ExportName, Header.PackageName()))
}

/*
================
Tests
================
*/

#[cfg(test)]
mod Tests
{

use crate::common::EEngineVersion;
use crate::container::{FContainerOptions, FIoStoreEnvironment};
use super::*;

#[test]
fn TestDebug() -> Result<()>
{
    let EngineVersion = EEngineVersion::UE5_4;

    let PakPath = "tests/UE5_4/ContainerExample";
    let Options = FContainerOptions { ParseContainerHeader: Some(EngineVersion), ..Default::default() };
    let Env = FIoStoreEnvironment::Open(PakPath, &Options)?;

    let PackageId = FPackageId::FromName("/Game/Blueprints/BP_CubeActor");

    let Ctx = FZenPackageContext::Build(&Env, EngineVersion, &[PackageId])?;

    let ZenHeader = Ctx.Lookup(PackageId)?;

    let mut NameMap = FLegacyNameMap::default();

    let _Bla = BuildImportTable(&Ctx, ZenHeader, &mut NameMap);

    /*
    let PackageId = FPackageId::FromRaw(5839142874408644308);

    let Ctx = FZenPackageContext::Build(&Env, PackageFileVersion, &[PackageId]);

    let ZenHeaderPath = "tests/UE5_4/BP_ThirdPersonCharacter.uheader";


    let OriginalHeaderBytes = fs::read(ZenHeaderPath).with_context(|| format!("Failed to open {:?}", ZenHeaderPath))?;
    let mut Reader = BinaryReader::New(&OriginalHeaderBytes);
    let ZenHeader = FZenPackageHeader::Read(&mut Reader, ContainerHeaderVersion, PackageFileVersion, None)?;
     */

    Ok(())
}

} // mod Tests
