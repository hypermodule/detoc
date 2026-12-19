#![allow(non_snake_case, non_upper_case_globals)]

use std::collections::HashSet;
use anyhow::{Context, Result};
use pretty_assertions::assert_eq;
use rstest::rstest;
use detoc::common::{EEngineVersion, FPackageId, FPackageIndex};
use detoc::container::{FContainerOptions, FIoStoreEnvironment};
use detoc::conversion::{ConvertPackageToLegacy, FSerializedAssetBundle, FZenPackageContext};
use detoc::io::{FBinaryReader, FBinaryWriter};
use detoc::legacy::{FLegacyPackageFileSummary, FLegacyPackageHeader};
use detoc::zen::FZenPackageHeader;

#[rstest]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/ContainerExample")]
#[case(EEngineVersion::UE5_5, "tests/UE5_5/ContainerExample")]
#[case(EEngineVersion::UE5_6, "tests/UE5_6/ContainerExample")]
#[case(EEngineVersion::UE5_7, "tests/UE5_7/ContainerExample")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerExample")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerExample1")]
fn TestZenToLegacyConversion(#[case] EngineVersion: EEngineVersion, #[case] ContainerDir: &str) -> Result<()>
{
    let Options = FContainerOptions { ParseContainerHeader: Some(EngineVersion), ..Default::default() };
    let Env = FIoStoreEnvironment::Open(ContainerDir, &Options)
        .with_context(|| format!("Failed to open IoStore container directory {ContainerDir:?}"))?;

    let mut Seen = HashSet::new();
    let mut TargetIds: Vec<FPackageId> = Vec::new();
    for Package in Env.Packages()
    {
        let RedirectedId = Env.ResolvePackageRedirect(Package.Id);
        if Seen.insert(RedirectedId)
        {
            TargetIds.push(RedirectedId);
        }
    }

    assert!(!TargetIds.is_empty(), "Expected at least one package in {ContainerDir:?}");

    let Ctx = FZenPackageContext::Build(&Env, EngineVersion, &TargetIds)?;

    for &PackageId in &TargetIds
    {
        let ZenHeader = Ctx.Lookup(PackageId)?;
        let PackageName = ZenHeader.PackageName();

        let Bundle = ConvertPackageToLegacy(&Ctx, PackageId)
            .with_context(|| format!("ConvertPackageToLegacy failed for {PackageName}"))?;

        let LegacyHeader = FLegacyPackageHeader::Read(&mut FBinaryReader::New(&Bundle.Uasset), EngineVersion)
            .with_context(|| format!("FLegacyPackageHeader::Read failed for {PackageName}"))?;

        // FLegacyPackageHeader round-trip
        let mut Writer = FBinaryWriter::New();
        let DesiredHeaderSize = Some(LegacyHeader.Summary.VersioningInfo.TotalHeaderSize as usize);
        LegacyHeader.Write(&mut Writer, EngineVersion, DesiredHeaderSize)
            .with_context(|| format!("FLegacyPackageHeader::Write failed for {PackageName}"))?;
        let RewrittenBytes = Writer.IntoBytes();

        assert_eq!(RewrittenBytes.len(), Bundle.Uasset.len(), "Round-tripped .uasset byte length mismatch for {PackageName}");
        assert_eq!(RewrittenBytes, Bundle.Uasset, "Round-tripped .uasset bytes differ for {PackageName}");

        let RoundTripped = FLegacyPackageHeader::Read(&mut FBinaryReader::New(&RewrittenBytes), EngineVersion)
            .with_context(|| format!("Round-tripped FLegacyPackageHeader::Read failed for {PackageName}"))?;
        assert_eq!(LegacyHeader, RoundTripped, "Round-tripped FLegacyPackageHeader struct mismatch for {PackageName}");

        ValidateLegacyBundle(&Ctx, ZenHeader, &Bundle, &LegacyHeader)?;
    }

    Ok(())
}

/*
================
Validation helpers
================
*/

fn ValidateLegacyBundle(
    Ctx: &FZenPackageContext,
    ZenHeader: &FZenPackageHeader,
    Bundle: &FSerializedAssetBundle,
    LegacyHeader: &FLegacyPackageHeader,
) -> Result<()>
{
    let PackageName = ZenHeader.PackageName();
    let ImportCount = LegacyHeader.Imports.len();
    let ExportCount = LegacyHeader.Exports.len();

    // NameMap
    let ZenNames = ZenHeader.NameMap.CopyRawNames();
    let LegacyNames = LegacyHeader.NameMap.CopyRawNames();
    assert_eq!(LegacyHeader.Summary.NamesReferencedFromExportDataCount as usize, ZenNames.len(), "{PackageName}");
    assert!(LegacyNames.starts_with(&ZenNames), "NameMap prefix mismatch in {PackageName}");

    // ImportMap
    assert!(ImportCount >= ZenHeader.ImportMap.len(), "Legacy Imports shorter than Zen ImportMap in {PackageName}");

    for (Index, Import) in LegacyHeader.Imports.iter().enumerate()
    {
        let Name = LegacyHeader.NameMap.Resolve(Import.ObjectName)?;
        assert!(Name != "/Engine/UnknownPackage" && Name != "UnknownExport", "Fallback import {Index} ({Name}) in {PackageName}");
        assert!(
            match Import.OuterIndex
            {
                FPackageIndex::Null => true,
                FPackageIndex::Import(Outer) => (Outer as usize) < ImportCount,
                _ => false,
            },
            "Invalid import OuterIndex on import {Index} in {PackageName}"
        );
    }

    for (Slot, &ZenImport) in ZenHeader.ImportMap.iter().enumerate()
    {
        if ZenImport.IsScriptImport()
        {
            let Expected = Ctx.ResolveScriptObjectName(Ctx.FindScriptObject(ZenImport)?.ObjectName);
            let Actual = LegacyHeader.NameMap.Resolve(LegacyHeader.Imports[Slot].ObjectName)?;

            assert_eq!(Actual.as_ref(), Expected.as_ref(), "Pinned import slot {Slot} mismatch in {PackageName}");
        }
    }

    // FPackageIndex references & .uasset/.uexp layout
    let TotalHeaderSize = LegacyHeader.Summary.VersioningInfo.TotalHeaderSize as usize;
    assert_eq!(TotalHeaderSize, Bundle.Uasset.len(), "TotalHeaderSize mismatch in {PackageName}");
    assert_eq!(ExportCount, ZenHeader.ExportMap.len(), "Export count mismatch in {PackageName}");

    let UexpPayloadLen = Bundle.Uexp.len().checked_sub(size_of::<u32>()).context("Missing .uexp trailing magic")?;
    let TrailingMagic = u32::from_le_bytes(Bundle.Uexp[UexpPayloadLen..].try_into()?);
    assert_eq!(TrailingMagic, FLegacyPackageFileSummary::MAGIC, "Invalid .uexp trailing magic in {PackageName}");

    let IsValidIndex = |Index: FPackageIndex| match Index
    {
        FPackageIndex::Null => true,
        FPackageIndex::Import(ImportIndex) => (ImportIndex as usize) < ImportCount,
        FPackageIndex::Export(ExportIndex) => (ExportIndex as usize) < ExportCount,
    };

    let mut MaxUexpDataEnd = 0usize;
    for Export in &LegacyHeader.Exports
    {
        let Indexes = [Export.ClassIndex, Export.SuperIndex, Export.TemplateIndex, Export.OuterIndex];
        assert!(Indexes.into_iter().all(&IsValidIndex), "Invalid export index in {PackageName}");
        let End = usize::try_from(Export.SerialOffset)?.checked_add(usize::try_from(Export.SerialSize)?);
        assert!(End.is_some_and(|E| E <= UexpPayloadLen), "Export serial range out of bounds in {PackageName}");
        MaxUexpDataEnd = MaxUexpDataEnd.max(End.unwrap());
    }

    assert!(
        LegacyHeader.PreloadDependencies.iter().copied().all(&IsValidIndex),
        "Invalid PreloadDependencies index in {PackageName}"
    );

    // DataResources
    assert_eq!(LegacyHeader.DataResources.len(), ZenHeader.BulkData.len(), "DataResources count mismatch in {PackageName}");

    for Resource in &LegacyHeader.DataResources
    {
        let Flags = Resource.LegacyBulkDataFlags;
        if Resource.SerialSize == 0 || (Flags & (BULKDATA_UNUSED | BULKDATA_FORCE_INLINE_PAYLOAD)) != 0
        {
            continue;
        }

        let Size = usize::try_from(Resource.SerialSize)?;
        let Offset = usize::try_from(Resource.SerialOffset)?;

        let (BufLen, RelOffset, bInUexp) = if (Flags & BULKDATA_OPTIONAL_PAYLOAD) != 0
        {
            (Bundle.Uptnl.as_deref().context("Missing .uptnl")?.len(), Offset, false)
        }
        else if (Flags & (BULKDATA_PAYLOAD_IN_SEPARATE_FILE | BULKDATA_MEMORY_MAPPED_PAYLOAD))
            == (BULKDATA_PAYLOAD_IN_SEPARATE_FILE | BULKDATA_MEMORY_MAPPED_PAYLOAD)
        {
            (Bundle.Mubulk.as_deref().context("Missing .m.ubulk")?.len(), Offset, false)
        }
        else if (Flags & BULKDATA_PAYLOAD_IN_SEPARATE_FILE) != 0
        {
            (Bundle.Ubulk.as_deref().context("Missing .ubulk")?.len(), Offset, false)
        }
        else if (Flags & BULKDATA_PAYLOAD_AT_END_OF_FILE) != 0
        {
            (UexpPayloadLen, Offset.checked_sub(TotalHeaderSize).context("DataResource offset < TotalHeaderSize")?, true)
        }
        else
        {
            continue;
        };

        let End = RelOffset.checked_add(Size);
        assert!(End.is_some_and(|E| E <= BufLen), "DataResource out of bounds in {PackageName}");
        if bInUexp
        {
            MaxUexpDataEnd = MaxUexpDataEnd.max(End.unwrap());
        }
    }

    assert_eq!(
        MaxUexpDataEnd,
        UexpPayloadLen,
        "Unexpected trailing bytes before .uexp magic in {PackageName}"
    );

    Ok(())
}

/*
================
BulkDataFlags
================
*/

const BULKDATA_PAYLOAD_AT_END_OF_FILE: u32   = 1 << 0;
const BULKDATA_UNUSED: u32                   = 1 << 5;
const BULKDATA_FORCE_INLINE_PAYLOAD: u32     = 1 << 6;
const BULKDATA_PAYLOAD_IN_SEPARATE_FILE: u32 = 1 << 8;
const BULKDATA_OPTIONAL_PAYLOAD: u32         = 1 << 11;
const BULKDATA_MEMORY_MAPPED_PAYLOAD: u32    = 1 << 12;
