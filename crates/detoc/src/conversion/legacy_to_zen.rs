use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use anyhow::{ensure, Context, Result};
use crate::common::{EEngineVersion, EIoContainerHeaderVersion, EMappedNameType, EZenPackageVersion, FNameMap};
use crate::common::{FPackageId, FPackageIndex};
use crate::common::hashing::CityHashUtf16IgnoreAsciiCase;
use crate::container::FFilePackageStoreEntry;
use crate::conversion::FSerializedAssetBundle;
use crate::io::{FBinaryReader, FBinaryWriter};
use crate::legacy::{EPackageFlags, FLegacyPackageFileSummary, FLegacyPackageHeader};
use crate::zen::{EExportCommandType, EExportFilterFlags, EObjectFlags, FExternalPackageDependency, FExternalDependencyArc};
use crate::zen::{FBulkDataMapEntry, FDependencyBundleEntry, FDependencyBundleHeader, FPackageImportReference};
use crate::zen::{FExportBundleEntry, FExportBundleHeader, FExportMapEntry, FInternalDependencyArc};
use crate::zen::{FPackageObjectIndex, FZenPackageHeader, FZenPackageSummary, FZenPackageVersioningInfo};

/*
================
ConvertLegacyToZen
================
*/

pub fn ConvertLegacyToZen(Bundle: &FSerializedAssetBundle, EngineVersion: EEngineVersion) -> Result<FConvertedZenPackage>
{
    let mut Reader = FBinaryReader::New(&Bundle.Uasset);
    let LegacyHeader = FLegacyPackageHeader::Read(&mut Reader, EngineVersion)
        .context("Failed to read legacy package header")?;

    let ZenHeader = BuildZenHeader(&LegacyHeader, EngineVersion.ContainerHeaderVersion())?;
    SerializeZenPackage(&LegacyHeader, &ZenHeader, &Bundle.Uexp, EngineVersion)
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
        &ImportTable,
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

fn BuildImportTable(LegacyHeader: &FLegacyPackageHeader) -> Result<FZenImportTable>
{
    let mut ImportMap: Vec<FPackageObjectIndex> = Vec::with_capacity(LegacyHeader.Imports.len());
    let mut ImportedPublicExportHashes: Vec<u64> = Vec::new();
    let mut ExportHashLookup: HashMap<u64, u32> = HashMap::new();

    let mut Packages: BTreeMap<FPackageId, String> = BTreeMap::new(); // Sorted cause UE binary searches by FPackageId
    let mut PendingImports: Vec<(usize, FPackageId, u32)> = Vec::new();

    for (ImportIndex, Import) in LegacyHeader.Imports.iter().enumerate()
    {
        let ObjectPath = FObjectPath::Resolve(LegacyHeader, FPackageIndex::Import(ImportIndex as u32))?;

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

    Ok(FZenImportTable
    {
        ImportMap,
        ImportedPackages,
        ImportedPackageNames,
        ImportedPublicExportHashes
    })
}

#[derive(Debug)]
struct FZenImportTable
{
    ImportMap: Vec<FPackageObjectIndex>,
    ImportedPackages: Vec<FPackageId>,
    ImportedPackageNames: Vec<String>,
    ImportedPublicExportHashes: Vec<u64>,
}

impl FZenImportTable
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

} // impl FZenImportTable

/*
================
BuildExportMap
================
*/

fn BuildExportMap(
    LegacyHeader: &FLegacyPackageHeader,
    ImportTable: &FZenImportTable,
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
            let ObjectPath = FObjectPath::Resolve(LegacyHeader, FPackageIndex::Export(ExportIndex as u32))?;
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

#[derive(Debug, Default)]
struct FZenDependencyBundles
{
    ExportBundleHeaders: Vec<FExportBundleHeader>,
    ExportBundleEntries: Vec<FExportBundleEntry>,
    DependencyBundleHeaders: Vec<FDependencyBundleHeader>,
    DependencyBundleEntries: Vec<FDependencyBundleEntry>,
    InternalDependencyArcs: Vec<FInternalDependencyArc>,
    ExternalPackageDependencies: Vec<FExternalPackageDependency>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
struct FDependencyGraphNode
{
    PackageIndex: FPackageIndex,
    CommandType: EExportCommandType,
}

struct FExportPreloadDependencies<'a>
{
    CreateBeforeCreate: &'a [FPackageIndex],
    SerializeBeforeCreate: &'a [FPackageIndex],
    CreateBeforeSerialize: &'a [FPackageIndex],
    SerializeBeforeSerialize: &'a [FPackageIndex],
}

fn BuildDependencyBundles(
    LegacyHeader: &FLegacyPackageHeader,
    ImportTable: &FZenImportTable,
    ExportMap: &[FExportMapEntry],
    ContainerHeaderVersion: EIoContainerHeaderVersion,
) -> Result<FZenDependencyBundles>
{
    let ExportCount = LegacyHeader.Exports.len();
    let mut PreloadDeps: Vec<Option<FExportPreloadDependencies<'_>>> = Vec::with_capacity(ExportCount);
    let mut ExportDependencies = HashMap::with_capacity(ExportCount * 2);

    for (ExportIndex, Export) in LegacyHeader.Exports.iter().enumerate()
    {
        let PackageIndex = FPackageIndex::Export(ExportIndex as u32);
        let CreateNode = FDependencyGraphNode { PackageIndex, CommandType: EExportCommandType::Create };
        let SerializeNode = FDependencyGraphNode { PackageIndex, CommandType: EExportCommandType::Serialize };

        let mut CreateDeps = Vec::new();
        let mut SerializeDeps = Vec::new();

        // Export's Serialize has a dependency on its own Create
        SerializeDeps.push(CreateNode);

        let mut ExportPreloadDeps = None;
        if Export.FirstExportDependencyIndex >= 0 // It's -1 when export has no preload dependencies
        {
            let Base = usize::try_from(Export.FirstExportDependencyIndex)?;
            let Sbs = usize::try_from(Export.SerializeBeforeSerializeDependencies)?;
            let Cbs = usize::try_from(Export.CreateBeforeSerializeDependencies)?;
            let Sbc = usize::try_from(Export.SerializeBeforeCreateDependencies)?;
            let Cbc = usize::try_from(Export.CreateBeforeCreateDependencies)?;

            let Total = Base + Sbs + Cbs + Sbc + Cbc;
            ensure!(
                Total <= LegacyHeader.PreloadDependencies.len(),
                "Export {} PreloadDependencies range ({}..{}) out of bounds ({})",
                ExportIndex, Base, Total, LegacyHeader.PreloadDependencies.len()
            );

            let Deps = FExportPreloadDependencies
            {
                SerializeBeforeSerialize: &LegacyHeader.PreloadDependencies[Base..Base + Sbs],
                CreateBeforeSerialize: &LegacyHeader.PreloadDependencies[Base + Sbs..Base + Sbs + Cbs],
                SerializeBeforeCreate: &LegacyHeader.PreloadDependencies[Base + Sbs + Cbs..Base + Sbs + Cbs + Sbc],
                CreateBeforeCreate: &LegacyHeader.PreloadDependencies[Base + Sbs + Cbs + Sbc..Base + Sbs + Cbs + Sbc + Cbc],
            };

            // 1. CreateBeforeCreate -> CreateDeps
            for &Dep in Deps.CreateBeforeCreate
            {
                CreateDeps.push(FDependencyGraphNode { PackageIndex: Dep, CommandType: EExportCommandType::Create });
            }

            // 2. SerializeBeforeCreate -> CreateDeps
            for &Dep in Deps.SerializeBeforeCreate
            {
                CreateDeps.push(FDependencyGraphNode { PackageIndex: Dep, CommandType: EExportCommandType::Serialize });
            }

            // 3. CreateBeforeSerialize -> SerializeDeps
            for &Dep in Deps.CreateBeforeSerialize
            {
                SerializeDeps.push(FDependencyGraphNode { PackageIndex: Dep, CommandType: EExportCommandType::Create });
            }

            // 4. SerializeBeforeSerialize -> SerializeDeps
            for &Dep in Deps.SerializeBeforeSerialize
            {
                SerializeDeps.push(FDependencyGraphNode { PackageIndex: Dep, CommandType: EExportCommandType::Serialize });
            }

            ExportPreloadDeps = Some(Deps);
        }

        PreloadDeps.push(ExportPreloadDeps);
        ExportDependencies.insert(CreateNode, CreateDeps);
        ExportDependencies.insert(SerializeNode, SerializeDeps);
    }

    let LoadOrder = SortExportLoadOrder(ExportMap, &ExportDependencies)?;

    if ContainerHeaderVersion >= EIoContainerHeaderVersion::NoExportInfo // >= UE 5.3
    {
        Ok(BuildDependencyBundlesNew(&PreloadDeps, &ImportTable.ImportMap, LoadOrder))
    }
    else // < UE 5.3
    {
        BuildDependencyBundlesOld(ImportTable, ExportMap, LoadOrder, &ExportDependencies)
    }
}

fn BuildDependencyBundlesNew(
    PreloadDeps: &[Option<FExportPreloadDependencies<'_>>],
    ImportMap: &[FPackageObjectIndex],
    LoadOrder: Vec<FExportBundleEntry>,
) -> FZenDependencyBundles
{
    let GatherDeps = |Entries: &mut Vec<FDependencyBundleEntry>, Deps: &[FPackageIndex]| -> u32
    {
        let StartLen = Entries.len();

        for &Dep in Deps
        {
            let bInclude = match Dep
            {
                FPackageIndex::Export(_) => true,
                FPackageIndex::Import(Index) => ImportMap.get(Index as usize).is_some_and(|Obj| Obj.IsPackageImport()),
                FPackageIndex::Null => false,
            };

            if bInclude
            {
                Entries.push(FDependencyBundleEntry::New(Dep));
            }
        }

        (Entries.len() - StartLen) as u32
    };

    let mut DependencyBundleHeaders = Vec::with_capacity(PreloadDeps.len());
    let mut DependencyBundleEntries = Vec::new();

    for ExportDeps in PreloadDeps
    {
        let Header = match ExportDeps
        {
            Some(Deps) =>
            {
                let FirstEntryIndex = DependencyBundleEntries.len() as i32;
                let CreateBeforeCreateDependencies = GatherDeps(&mut DependencyBundleEntries, Deps.CreateBeforeCreate);
                let SerializeBeforeCreateDependencies = GatherDeps(&mut DependencyBundleEntries, Deps.SerializeBeforeCreate);
                let CreateBeforeSerializeDependencies = GatherDeps(&mut DependencyBundleEntries, Deps.CreateBeforeSerialize);
                let SerializeBeforeSerializeDependencies = GatherDeps(&mut DependencyBundleEntries, Deps.SerializeBeforeSerialize);

                FDependencyBundleHeader
                {
                    FirstEntryIndex,
                    CreateBeforeCreateDependencies,
                    SerializeBeforeCreateDependencies,
                    CreateBeforeSerializeDependencies,
                    SerializeBeforeSerializeDependencies,
                }
            }
            None => FDependencyBundleHeader { FirstEntryIndex: -1, ..Default::default() },
        };

        DependencyBundleHeaders.push(Header);
    }

    FZenDependencyBundles
    {
        ExportBundleEntries: LoadOrder,
        DependencyBundleHeaders,
        DependencyBundleEntries,
        ..Default::default()
    }
}

fn BuildDependencyBundlesOld(
    ImportTable: &FZenImportTable,
    ExportMap: &[FExportMapEntry],
    LoadOrder: Vec<FExportBundleEntry>,
    ExportDependencies: &HashMap<FDependencyGraphNode, Vec<FDependencyGraphNode>>,
) -> Result<FZenDependencyBundles>
{
    let mut ExportBundleHeaders = Vec::new();
    let mut ExportToBundle = HashMap::with_capacity(LoadOrder.len());

    let mut CurrentBundleIndex: Option<usize> = None;
    let mut CurrentOffset: u64 = 0;

    // Partition LoadOrder into export bundles
    for (EntryIndex, Entry) in LoadOrder.iter().enumerate()
    {
        let BundleIndex = match CurrentBundleIndex
        {
            Some(Index) => Index,
            None =>
            {
                let NewIndex = ExportBundleHeaders.len();

                ExportBundleHeaders.push(FExportBundleHeader
                {
                    SerialOffset: CurrentOffset,
                    FirstEntryIndex: EntryIndex as u32,
                    EntryCount: 0,
                });

                CurrentBundleIndex = Some(NewIndex);
                NewIndex
            }
        };

        let Node = FDependencyGraphNode
        {
            PackageIndex: FPackageIndex::Export(Entry.LocalExportIndex),
            CommandType: Entry.CommandType,
        };

        ExportToBundle.insert(Node, BundleIndex as i32);
        ExportBundleHeaders[BundleIndex].EntryCount += 1;

        let Export = &ExportMap[Entry.LocalExportIndex as usize];

        if Entry.CommandType == EExportCommandType::Serialize
        {
            CurrentOffset += Export.CookedSerialSize;
        }

        // Export bundles close at a public export
        if Export.IsPublicExport()
        {
            CurrentBundleIndex = None;
        }
    }

    let mut ArcBuilder = FDependencyArcBuilder::New(ImportTable, &ExportToBundle);

    for ExportIndex in 0..ExportMap.len()
    {
        let PackageIndex = FPackageIndex::Export(ExportIndex as u32);

        for CommandType in [EExportCommandType::Create, EExportCommandType::Serialize]
        {
            let Node = FDependencyGraphNode { PackageIndex, CommandType };
            let ToBundleIndex = ExportToBundle[&Node];

            if let Some(Deps) = ExportDependencies.get(&Node)
            {
                for &Dep in Deps
                {
                    ArcBuilder.AddArc(ToBundleIndex, Dep)?;
                }
            }
        }
    }

    let (InternalDependencyArcs, ExternalPackageDependencies) = ArcBuilder.Finish();

    Ok(FZenDependencyBundles
    {
        ExportBundleHeaders,
        ExportBundleEntries: LoadOrder,
        InternalDependencyArcs,
        ExternalPackageDependencies,
        ..Default::default()
    })
}

struct FDependencyArcBuilder<'a>
{
    ImportTable: &'a FZenImportTable,
    ExportToBundle: &'a HashMap<FDependencyGraphNode, i32>,
    InternalArcs: Vec<FInternalDependencyArc>,
    SeenInternalArcs: HashSet<FInternalDependencyArc>,
    SeenExternalArcs: HashSet<FExternalDependencyArc>,
    ExternalDeps: Vec<FExternalPackageDependency>,
}

impl<'a> FDependencyArcBuilder<'a>
{

fn New(ImportTable: &'a FZenImportTable, ExportToBundle: &'a HashMap<FDependencyGraphNode, i32>) -> Self
{
    let ExternalDeps = ImportTable.ImportedPackages
        .iter()
        .map(|&PackageId| FExternalPackageDependency::New(PackageId, Vec::new()))
        .collect();

    Self
    {
        ImportTable,
        ExportToBundle,
        InternalArcs: Vec::new(),
        SeenInternalArcs: HashSet::new(),
        SeenExternalArcs: HashSet::new(),
        ExternalDeps,
    }
}

fn AddArc(&mut self, ToBundleIndex: i32, DepNode: FDependencyGraphNode) -> Result<()>
{
    match DepNode.PackageIndex
    {
        FPackageIndex::Export(_) => Ok(self.AddInternalArc(ToBundleIndex, DepNode)),
        FPackageIndex::Import(ImportIndex) => self.AddExternalArc(ToBundleIndex, ImportIndex, DepNode.CommandType),
        FPackageIndex::Null => Ok(()),
    }
}

fn Finish(self) -> (Vec<FInternalDependencyArc>, Vec<FExternalPackageDependency>)
{
    (self.InternalArcs, self.ExternalDeps)
}

fn AddInternalArc(&mut self, ToBundleIndex: i32, DepNode: FDependencyGraphNode)
{
    let FromBundleIndex = self.ExportToBundle[&DepNode];

    if FromBundleIndex != ToBundleIndex
    {
        let Arc = FInternalDependencyArc::New(FromBundleIndex, ToBundleIndex);

        if self.SeenInternalArcs.insert(Arc)
        {
            self.InternalArcs.push(Arc);
        }
    }
}

fn AddExternalArc(&mut self, ToBundleIndex: i32, ImportIndex: u32, CommandType: EExportCommandType) -> Result<()>
{
    let ObjectIndex = self.ImportTable.ImportMap.get(ImportIndex as usize).copied()
        .with_context(|| format!("Import index {} out of bounds", ImportIndex))?;

    if let Some(ImportRef) = ObjectIndex.ToPackageImportRef()
    {
        let Arc = FExternalDependencyArc::New(ImportIndex as i32, CommandType, ToBundleIndex);

        if self.SeenExternalArcs.insert(Arc)
        {
            let PackageIndex = ImportRef.ImportedPackageIndex() as usize;
            self.ExternalDeps[PackageIndex].ExternalDependencyArcs.push(Arc);
        }
    }

    Ok(())
}

} // impl<'a> FDependencyArcBuilder<'a>

// Topological sort with Kahn's algorithm
fn SortExportLoadOrder(
    ExportMap: &[FExportMapEntry],
    ExportDependencies: &HashMap<FDependencyGraphNode, Vec<FDependencyGraphNode>>,
) -> Result<Vec<FExportBundleEntry>>
{
    #[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
    struct FHeapKey
    {                                             // Ord for max heap:
        bIsPublicExport: bool,                    // 1. Public export (true) before non-public (false)
        CommandType: Reverse<EExportCommandType>, // 2. Create (0) before Serialize (1)
        ExportIndex: Reverse<u32>,                // 3. Lower ExportIndex first
    }

    let MakeKey = |ExportIndex: u32, CommandType: EExportCommandType| -> Result<FHeapKey>
    {
        let Entry = ExportMap.get(ExportIndex as usize)
            .with_context(|| format!("PreloadDependency export index {} out of bounds", ExportIndex))?;

        Ok(FHeapKey
        {
            bIsPublicExport: Entry.IsPublicExport(),
            CommandType: Reverse(CommandType),
            ExportIndex: Reverse(ExportIndex),
        })
    };

    let NodeCount = ExportMap.len() * 2;

    let mut DependencyToDependants: HashMap<FHeapKey, Vec<FHeapKey>> = HashMap::with_capacity(NodeCount);
    let mut IncomingCount: HashMap<FHeapKey, usize> = HashMap::with_capacity(NodeCount);
    for (Dependant, Deps) in ExportDependencies
    {
        let FPackageIndex::Export(DependantIndex) = Dependant.PackageIndex else { continue; };
        let DependantKey = MakeKey(DependantIndex, Dependant.CommandType)?;

        for &Dep in Deps
        {
            let FPackageIndex::Export(DepIndex) = Dep.PackageIndex else { continue; };
            let DepKey = MakeKey(DepIndex, Dep.CommandType)?;

            DependencyToDependants.entry(DepKey).or_default().push(DependantKey);
            *IncomingCount.entry(DependantKey).or_default() += 1;
        }
    }

    let mut Ready = BinaryHeap::with_capacity(NodeCount);
    for ExportIndex in 0..ExportMap.len() as u32
    {
        for CommandType in [EExportCommandType::Create, EExportCommandType::Serialize]
        {
            let Key = MakeKey(ExportIndex, CommandType)?;

            if !IncomingCount.contains_key(&Key)
            {
                Ready.push(Key);
            }
        }
    }

    let mut LoadOrder = Vec::with_capacity(NodeCount);
    while let Some(Current) = Ready.pop()
    {
        LoadOrder.push(FExportBundleEntry
        {
            LocalExportIndex: Current.ExportIndex.0,
            CommandType: Current.CommandType.0,
        });

        if let Some(Dependants) = DependencyToDependants.get(&Current)
        {
            for &Dependant in Dependants
            {
                let Count = IncomingCount.get_mut(&Dependant).unwrap();
                *Count -= 1;

                if *Count == 0
                {
                    Ready.push(Dependant);
                }
            }
        }
    }

    ensure!(
        LoadOrder.len() == NodeCount,
        "Failed to sort exports in load order due to circular preload dependencies"
    );

    Ok(LoadOrder)
}

/*
================
SerializeZenPackage
================
*/

fn SerializeZenPackage(
    LegacyHeader: &FLegacyPackageHeader,
    ZenHeader: &FZenPackageHeader,
    Uexp: &[u8],
    EngineVersion: EEngineVersion,
) -> Result<FConvertedZenPackage>
{
    let mut Writer = FBinaryWriter::New();
    let mut StoreEntry = FFilePackageStoreEntry::default();
    ZenHeader.Write(&mut Writer, ZenHeader.ContainerHeaderVersion, &mut StoreEntry)?;

    let mut Uexp = Uexp;
    if !EngineVersion.HasZenTrailingMagic()
    {
        Uexp = Uexp.strip_suffix(&FLegacyPackageFileSummary::MAGIC.to_le_bytes()).unwrap_or(Uexp);
    }

    if EngineVersion >= EEngineVersion::UE5_3
    {
        Writer.WriteBytes(Uexp)?;
    }
    else
    {
        WriteExportsInBundleOrder(&mut Writer, LegacyHeader, ZenHeader, Uexp)?;
    }

    let PackageName = LegacyHeader.Summary.PackageName.clone();
    let PackageId = FPackageId::FromName(&PackageName);
    let SourcePackageName = StripLocalization(&PackageName);

    Ok(FConvertedZenPackage
    {
        PackageId,
        PackageName,
        StoreEntry,
        PackageData: Writer.IntoBytes(),
        SourcePackageName,
    })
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

fn WriteExportsInBundleOrder(
    Writer: &mut FBinaryWriter,
    LegacyHeader: &FLegacyPackageHeader,
    ZenHeader: &FZenPackageHeader,
    Uexp: &[u8]
) -> Result<()>
{
    let mut CurrentOffset: u64 = 0;
    let mut MaxEndOffset: usize = 0;

    for BundleHeader in &ZenHeader.ExportBundleHeaders
    {
        ensure!(BundleHeader.SerialOffset == CurrentOffset);

        let First = BundleHeader.FirstEntryIndex as usize;
        let Last = First + BundleHeader.EntryCount as usize;
        ensure!(Last <= ZenHeader.ExportBundleEntries.len());

        for Entry in &ZenHeader.ExportBundleEntries[First..Last]
        {
            if Entry.CommandType != EExportCommandType::Serialize
            {
                continue;
            }

            let Export = &LegacyHeader.Exports[Entry.LocalExportIndex as usize];
            let ExportStart = usize::try_from(Export.SerialOffset)?;
            let ExportSize = usize::try_from(Export.SerialSize)?;
            let ExportEnd = ExportStart.checked_add(ExportSize).context("Export end offset overflow")?;
            ensure!(ExportEnd <= Uexp.len());

            Writer.WriteBytes(&Uexp[ExportStart..ExportEnd])?;
            MaxEndOffset = MaxEndOffset.max(ExportEnd);
            CurrentOffset += ExportSize as u64;
        }
    }

    // Preserve any trailing data
    let ExtraData = &Uexp[MaxEndOffset..];
    if !ExtraData.is_empty()
    {
        Writer.WriteBytes(ExtraData)?;
    }

    Ok(())
}

/*
================
FConvertedZenPackage
================
*/

#[derive(Debug)]
pub struct FConvertedZenPackage
{
    pub PackageId: FPackageId,
    pub PackageName: String,
    pub StoreEntry: FFilePackageStoreEntry,
    pub PackageData: Vec<u8>,
    pub SourcePackageName: Option<String>,
}

/*
================
FObjectPath
================
*/

#[derive(Debug)]
struct FObjectPath
{
    PackageName: String,
    PackageRelativePath: String,
}

impl FObjectPath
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

    Ok(FObjectPath { PackageName, PackageRelativePath })
}

} // impl FObjectPath
