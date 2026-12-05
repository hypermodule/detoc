use std::collections::{BTreeMap, HashMap, HashSet};
use anyhow::{ensure, Context, Result};
use crate::common::{EIoContainerHeaderVersion, EMappedNameType, EZenPackageVersion, FNameMap};
use crate::common::{FPackageFileVersion, FPackageId, FPackageIndex};
use crate::common::hashing::CityHashUtf16IgnoreAsciiCase;
use crate::container::FFilePackageStoreEntry;
use crate::conversion::FSerializedAssetBundle;
use crate::io::BinaryReader;
use crate::legacy::{EPackageFlags, FLegacyPackageHeader};
use crate::zen::{EExportFilterFlags, EObjectFlags, ExternalPackageDependency, FBulkDataMapEntry, FDependencyBundleEntry, FDependencyBundleHeader, FPackageImportReference};
use crate::zen::{FExportBundleEntry, FExportBundleHeader, FExportMapEntry, FInternalDependencyArc};
use crate::zen::{FPackageObjectIndex, FZenPackageHeader, FZenPackageSummary, FZenPackageVersioningInfo};

/*
================
ConvertLegacyToZen
================
*/

pub fn ConvertLegacyToZen(
    Bundle: &FSerializedAssetBundle,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
    PackageFileVersion: FPackageFileVersion
) -> Result<ConvertedZenPackage>
{
    let mut Reader = BinaryReader::New(&Bundle.Uasset);
    let LegacyHeader = FLegacyPackageHeader::Read(&mut Reader, PackageFileVersion)
        .context("Failed to read legacy package header")?;

    let ZenHeader = BuildZenHeader(&LegacyHeader, ContainerHeaderVersion)?;
    SerializeZenPackage(&LegacyHeader, &ZenHeader, &Bundle.Uexp)
}

/*
================
BuildZenHeader
================
*/

fn BuildZenHeader(
    LegacyHeader: &FLegacyPackageHeader,
    ContainerHeaderVersion: EIoContainerHeaderVersion,
) -> Result<FZenPackageHeader>
{
    ensure!((LegacyHeader.Summary.PackageFlags & EPackageFlags::Cooked as u32) != 0, "Legacy package is not cooked");
    ensure!(LegacyHeader.Summary.SoftObjectPaths.Count == 0, "Legacy package contains soft object paths");

    let mut NameMap = BuildInitialNameMap(LegacyHeader)?;
    let ImportTable = BuildImportTable(LegacyHeader)?;
    let ExportMap = BuildExportMap(LegacyHeader, &ImportTable, &mut NameMap)?;
    let Summary = BuildSummary(LegacyHeader, &mut NameMap)?;
    let VersioningInfo = BuildVersioningInfo(LegacyHeader, ContainerHeaderVersion);
    let BulkData = BuildBulkData(LegacyHeader);

    let Bundles = BuildDependencyBundles(
        LegacyHeader,
        &ImportTable.ImportMap,
        &ImportTable.ImportedPackages,
        &ExportMap,
        ContainerHeaderVersion,
    )?;

    let Header = FZenPackageHeader
    {
        Summary,
        VersioningInfo,
        NameMap,
        BulkData,
        ImportedPublicExportHashes: ImportTable.ImportedPublicExportHashes,
        ImportMap: ImportTable.ImportMap,
        ExportMap,
        ExportBundleHeaders: Bundles.ExportBundleHeaders,
        ExportBundleEntries: Bundles.ExportBundleEntries,
        DependencyBundleHeaders: Bundles.DependencyBundleHeaders,
        DependencyBundleEntries: Bundles.DependencyBundleEntries,
        ImportedPackageNames: ImportTable.ImportedPackageNames,
        ImportedPackages: ImportTable.ImportedPackages,
        ShaderMapHashes: Vec::new(),
        bIsUnversioned: LegacyHeader.Summary.VersioningInfo.bIsUnversioned,
        InternalDependencyArcs: Bundles.InternalDependencyArcs,
        ExternalPackageDependencies: Bundles.ExternalPackageDependencies,
        ContainerHeaderVersion,
    };

    Ok(Header)
}

/*
================
BuildInitialNameMap
================
*/

fn BuildInitialNameMap(LegacyHeader: &FLegacyPackageHeader) -> Result<FNameMap>
{
    let mut RawNames = LegacyHeader.NameMap.CopyRawNames();

    let ExportNameCount = usize::try_from(LegacyHeader.Summary.NamesReferencedFromExportDataCount)?;
    ensure!(ExportNameCount <= RawNames.len(), "Export name count exceeds legacy name map length");
    RawNames.truncate(ExportNameCount);

    Ok(FNameMap::CreateFromNames(EMappedNameType::Package, RawNames))
}

/*
================
BuildImportTable
================
*/

fn BuildImportTable(LegacyHeader: &FLegacyPackageHeader) -> Result<ZenImportTable>
{
    let mut ImportMap: Vec<FPackageObjectIndex> = Vec::with_capacity(LegacyHeader.Imports.len());
    let mut ImportedPublicExportHashes: Vec<u64> = Vec::new();
    let mut ExportHashLookup: HashMap<u64, u32> = HashMap::new();

    let mut Packages: BTreeMap<FPackageId, String> = BTreeMap::new(); // Sorted cause UE binary searches by FPackageId
    let mut PendingImports: Vec<(usize, FPackageId, u32)> = Vec::new();

    for (ImportIndex, Import) in LegacyHeader.Imports.iter().enumerate()
    {
        let ObjectPath = ObjectPath::Resolve(LegacyHeader, FPackageIndex::Import(ImportIndex as u32))?;

        // Case 1: /Script/ import -> ScriptImport
        if ObjectPath.PackageName.starts_with("/Script/")
        {
            ImportMap.push(FPackageObjectIndex::FromObjectPath(&ObjectPath.FullName()));
            continue;
        }

        // Case 2: Package import -> null
        if Import.IsPackage()
        {
            let ClassName = LegacyHeader.NameMap.Resolve(Import.ClassName)?;
            if ClassName.eq_ignore_ascii_case("PrestreamPackage")
            {
                let PackageId = FPackageId::FromName(&ObjectPath.PackageName);
                Packages.entry(PackageId).or_insert(ObjectPath.PackageName);
            }

            ImportMap.push(FPackageObjectIndex::NULL);
            continue;
        }

        // Case 3: Importing an export from another cooked package
        let ExportHash = ObjectPath.PublicExportHash();
        let HashIndex = *ExportHashLookup.entry(ExportHash).or_insert_with(|| {
            let NewIndex = ImportedPublicExportHashes.len() as u32;
            ImportedPublicExportHashes.push(ExportHash);
            NewIndex
        });

        let PackageId = FPackageId::FromName(&ObjectPath.PackageName);
        Packages.entry(PackageId).or_insert(ObjectPath.PackageName);
        PendingImports.push((ImportIndex, PackageId, HashIndex));
        ImportMap.push(FPackageObjectIndex::NULL); // Patched below once package order is final
    }

    let (ImportedPackages, ImportedPackageNames): (Vec<_>, Vec<_>) = Packages.into_iter().unzip();

    for (ImportIndex, PackageId, HashIndex) in PendingImports
    {
        let PackageIndex = ImportedPackages.binary_search(&PackageId).unwrap() as u32;
        let ImportRef = FPackageImportReference::New(PackageIndex, HashIndex);
        ImportMap[ImportIndex] = FPackageObjectIndex::FromPackageImport(ImportRef);
    }

    Ok(ZenImportTable
    {
        ImportMap,
        ImportedPackages,
        ImportedPackageNames,
        ImportedPublicExportHashes
    })
}

#[derive(Debug)]
struct ZenImportTable
{
    ImportMap: Vec<FPackageObjectIndex>,
    ImportedPackages: Vec<FPackageId>,
    ImportedPackageNames: Vec<String>,
    ImportedPublicExportHashes: Vec<u64>,
}

impl ZenImportTable
{

fn Resolve(&self, PackageIndex: FPackageIndex) -> Result<FPackageObjectIndex>
{
    match PackageIndex
    {
        FPackageIndex::Null => Ok(FPackageObjectIndex::NULL),
        FPackageIndex::Export(Index) => Ok(FPackageObjectIndex::FromExport(Index)),
        FPackageIndex::Import(Index) =>
        {
            self.ImportMap.get(Index as usize)
                .copied()
                .with_context(|| format!("Import index {} is out of bounds", Index))
        }
    }
}

} // impl ZenImportTable

/*
================
BuildExportMap
================
*/

fn BuildExportMap(
    LegacyHeader: &FLegacyPackageHeader,
    ImportTable: &ZenImportTable,
    NameMap: &mut FNameMap
) -> Result<Vec<FExportMapEntry>>
{
    let mut ExportMap = Vec::with_capacity(LegacyHeader.Exports.len());

    for (ExportIndex, Export) in LegacyHeader.Exports.iter().enumerate()
    {
        let CookedSerialOffset = u64::try_from(Export.SerialOffset)?;
        let CookedSerialSize = u64::try_from(Export.SerialSize)?;

        let RawObjectName = LegacyHeader.NameMap.Resolve(Export.ObjectName)?;
        let ObjectName = NameMap.Store(&RawObjectName);

        let OuterIndex = ImportTable.Resolve(Export.OuterIndex)?;
        let ClassIndex = ImportTable.Resolve(Export.ClassIndex)?;
        let SuperIndex = ImportTable.Resolve(Export.SuperIndex)?;
        let TemplateIndex = ImportTable.Resolve(Export.TemplateIndex)?;

        let bIsPublic = (Export.ObjectFlags & EObjectFlags::Public as u32) != 0 || Export.bGeneratePublicHash;
        let PublicExportHash = if bIsPublic
        {
            let ObjectPath = ObjectPath::Resolve(LegacyHeader, FPackageIndex::Export(ExportIndex as u32))?;
            ObjectPath.PublicExportHash()
        }
        else
        {
            0
        };

        let FilterFlags = if Export.bNotForClient
        {
            EExportFilterFlags::NotForClient
        }
        else if Export.bNotForServer
        {
            EExportFilterFlags::NotForServer
        }
        else
        {
            EExportFilterFlags::None
        };

        ExportMap.push(FExportMapEntry
        {
            CookedSerialOffset,
            CookedSerialSize,
            ObjectName,
            OuterIndex,
            ClassIndex,
            SuperIndex,
            TemplateIndex,
            PublicExportHash,
            ObjectFlags: Export.ObjectFlags,
            FilterFlags,
            Padding: [0; 3],
        });
    }

    Ok(ExportMap)
}

/*
================
BuildSummary
================
*/

fn BuildSummary(LegacyHeader: &FLegacyPackageHeader, NameMap: &mut FNameMap) -> Result<FZenPackageSummary>
{
    let Name = NameMap.Store(&LegacyHeader.Summary.PackageName);
    let CookedHeaderSize = u32::try_from(LegacyHeader.Summary.VersioningInfo.TotalHeaderSize)?;
    let bHasVersioningInfo = !LegacyHeader.Summary.VersioningInfo.bIsUnversioned;
    let PackageFlags = LegacyHeader.Summary.PackageFlags;

    Ok(FZenPackageSummary
    {
        bHasVersioningInfo,
        Name,
        PackageFlags,
        CookedHeaderSize,
        ..Default::default() // Populated by FZenPackageHeader::Write
    })
}

/*
================
BuildVersioningInfo
================
*/

fn BuildVersioningInfo(
    LegacyHeader: &FLegacyPackageHeader,
    ContainerHeaderVersion: EIoContainerHeaderVersion
) -> FZenPackageVersioningInfo
{
    let LegacyVersion = &LegacyHeader.Summary.VersioningInfo;
    let ZenVersion = EZenPackageVersion::Infer(ContainerHeaderVersion, LegacyVersion.PackageFileVersion);

    FZenPackageVersioningInfo
    {
        ZenVersion,
        PackageFileVersion: LegacyVersion.PackageFileVersion,
        LicenseeVersion: LegacyVersion.LicenseeVersion,
        CustomVersions: LegacyVersion.CustomVersions.clone(),
    }
}

/*
================
BuildBulkData
================
*/

fn BuildBulkData(LegacyHeader: &FLegacyPackageHeader) -> Vec<FBulkDataMapEntry>
{
    LegacyHeader.DataResources
        .iter()
        .map(|Resource| FBulkDataMapEntry
        {
            SerialOffset: Resource.SerialOffset,
            DuplicateSerialOffset: Resource.DuplicateSerialOffset,
            SerialSize: Resource.SerialSize,
            Flags: Resource.LegacyBulkDataFlags,
            CookedIndex: Resource.CookedIndex,
            Padding: [0; 3]
        })
        .collect()
}

/*
================
BuildDependencyBundles
================
*/

fn BuildDependencyBundles(
    LegacyHeader: &FLegacyPackageHeader,
    ImportMap: &[FPackageObjectIndex],
    ImportedPackages: &[FPackageId],
    ExportMap: &[FExportMapEntry],
    ContainerHeaderVersion: EIoContainerHeaderVersion,
) -> Result<ZenDependencyBundles>
{
    todo!()
}

#[derive(Debug)]
struct ZenDependencyBundles
{
    ExportBundleHeaders: Vec<FExportBundleHeader>,
    ExportBundleEntries: Vec<FExportBundleEntry>,
    DependencyBundleHeaders: Vec<FDependencyBundleHeader>,
    DependencyBundleEntries: Vec<FDependencyBundleEntry>,
    InternalDependencyArcs: Vec<FInternalDependencyArc>,
    ExternalPackageDependencies: Vec<ExternalPackageDependency>,
}

/*
================
SerializeZenPackage
================
*/

fn SerializeZenPackage(
    LegacyHeader: &FLegacyPackageHeader,
    ZenHeader: &FZenPackageHeader,
    PackageData: &[u8],
) -> Result<ConvertedZenPackage>
{
    todo!()
}

// /Game/L10N/<Culture>/<Rest> -> /Game/<Rest>
fn StripLocalization(PackageName: &str) -> Option<String>
{
    let Parts: Vec<&str> = PackageName.strip_prefix('/')?.splitn(4, '/').collect();

    if Parts.len() != 4
        || Parts[0].is_empty()
        || !Parts[1].eq_ignore_ascii_case("L10N")
        || Parts[2].is_empty()
        || Parts[3].is_empty()
    {
        return None;
    }

    Some(format!("/{}/{}", Parts[0], Parts[3]))
}

/*
================
ConvertedZenPackage
================
*/

#[derive(Debug)]
pub struct ConvertedZenPackage
{
    pub PackageId: FPackageId,
    pub PackageName: String,
    pub StoreEntry: FFilePackageStoreEntry,
    pub PackageData: Vec<u8>,
    pub SourcePackageName: Option<String>,
}

/*
================
ObjectPath
================
*/

#[derive(Debug)]
struct ObjectPath
{
    PackageName: String,
    PackageRelativePath: String,
}

impl ObjectPath
{

fn FullName(&self) -> String
{
    if self.PackageRelativePath.is_empty()
    {
        self.PackageName.clone()
    }
    else
    {
        format!("{}/{}", self.PackageName, self.PackageRelativePath)
    }
}

fn PublicExportHash(&self) -> u64
{
    debug_assert!(!self.PackageRelativePath.is_empty());
    CityHashUtf16IgnoreAsciiCase(&self.PackageRelativePath)
}

fn Resolve(LegacyHeader: &FLegacyPackageHeader, PackageIndex: FPackageIndex) -> Result<Self>
{
    ensure!(!PackageIndex.IsNull(), "Can't resolve object path for null package index");

    // Walk OuterIndex from innermost to outermost
    let mut OuterChain = Vec::new();
    let mut Visited = HashSet::new();
    let mut Current = PackageIndex;
    while !Current.IsNull()
    {
        ensure!(Visited.insert(Current), "Cycle detected in OuterIndex chain starting at {:?}", PackageIndex);
        OuterChain.push(Current);

        Current = match Current
        {
            FPackageIndex::Import(Index) =>
            {
                LegacyHeader.Imports.get(Index as usize)
                    .with_context(|| format!("Import index {} out of bounds", Index))?
                    .OuterIndex
            }
            FPackageIndex::Export(Index) =>
            {
                LegacyHeader.Exports.get(Index as usize)
                    .with_context(|| format!("Export index {} out of bounds", Index))?
                    .OuterIndex
            }
            FPackageIndex::Null => unreachable!(),
        };
    }

    // Reverse so outermost comes first (Package -> Asset -> Object)
    OuterChain.reverse();

    let (PackageName, StartIndex) = match OuterChain[0]
    {
        FPackageIndex::Import(Index) =>
        {
            let Name = LegacyHeader.NameMap.Resolve(LegacyHeader.Imports[Index as usize].ObjectName)?;
            (Name.into_owned(), 1)
        }
        FPackageIndex::Export(_) => (LegacyHeader.Summary.PackageName.clone(), 0),
        FPackageIndex::Null => unreachable!(),
    };

    let mut PackageRelativePath = String::new();
    for &Outer in &OuterChain[StartIndex..]
    {
        if !PackageRelativePath.is_empty()
        {
            PackageRelativePath.push('/');
        }

        let Segment = match Outer
        {
            FPackageIndex::Import(Index) =>
            {
                LegacyHeader.NameMap.Resolve(LegacyHeader.Imports[Index as usize].ObjectName)?
            }
            FPackageIndex::Export(Index) =>
            {
                LegacyHeader.NameMap.Resolve(LegacyHeader.Exports[Index as usize].ObjectName)?
            }
            FPackageIndex::Null => unreachable!(),
        };

        PackageRelativePath.push_str(&Segment);
    }

    Ok(ObjectPath { PackageName, PackageRelativePath })
}


} // impl ObjectPath
