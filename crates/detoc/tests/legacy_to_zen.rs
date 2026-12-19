#![allow(non_snake_case, non_upper_case_globals)]

use std::collections::HashSet;
use anyhow::{Context, Result};
use pretty_assertions::assert_eq;
use rstest::rstest;
use detoc::common::{EIoChunkType, EEngineVersion, FPackageId};
use detoc::container::{FContainerOptions, FIoStoreEnvironment};
use detoc::conversion::{ConvertLegacyToZen, ConvertPackageToLegacy, FZenPackageContext};
use detoc::io::FBinaryReader;
use detoc::zen::FZenPackageHeader;

#[rstest]
#[case(EEngineVersion::UE5_4, "tests/UE5_4/ContainerExample")]
#[case(EEngineVersion::UE5_5, "tests/UE5_5/ContainerExample")]
#[case(EEngineVersion::UE5_6, "tests/UE5_6/ContainerExample")]
#[case(EEngineVersion::UE5_7, "tests/UE5_7/ContainerExample")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerExample")]
#[case(EEngineVersion::UE5_8, "tests/UE5_8/ContainerExample1")]
fn TestLegacyToZenConversion(#[case] EngineVersion: EEngineVersion, #[case] ContainerDir: &str) -> Result<()>
{
    let PackageFileVersion = EngineVersion.PackageFileVersion();
    let ContainerHeaderVersion = EngineVersion.ContainerHeaderVersion();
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
        let OriginalHeader = Ctx.Lookup(PackageId)?;
        let PackageName = OriginalHeader.PackageName();

        let OriginalBytes = Ctx.ReadPackageChunk(PackageId, EIoChunkType::ExportBundleData)
            .with_context(|| format!("Failed to read original Zen chunk for {PackageName}"))?;

        let LegacyBundle = ConvertPackageToLegacy(&Ctx, PackageId)
            .with_context(|| format!("ConvertPackageToLegacy failed for {PackageName}"))?;

        let Converted = ConvertLegacyToZen(&LegacyBundle, EngineVersion)
            .with_context(|| format!("ConvertLegacyToZen failed for {PackageName}"))?;

        assert_eq!(Converted.PackageId, PackageId, "PackageId mismatch for {PackageName}");
        assert_eq!(Converted.PackageName, PackageName.as_ref(), "PackageName mismatch for {PackageName}");

        let mut Reader = FBinaryReader::New(&Converted.PackageData);
        let ConvertedHeader = FZenPackageHeader::Read(
            &mut Reader,
            ContainerHeaderVersion,
            PackageFileVersion,
            Some(&Converted.StoreEntry),
        )
        .with_context(|| format!("FZenPackageHeader::Read failed on round-tripped package {PackageName}"))?;

        assert_eq!(ConvertedHeader.Summary.CookedHeaderSize as usize, LegacyBundle.Uasset.len(), "CookedHeaderSize mismatch for {PackageName}");

        CompareZenHeaders(OriginalHeader, &ConvertedHeader, &PackageName);

        let OriginalPayload = &OriginalBytes[OriginalHeader.Summary.HeaderSize as usize..];
        let ConvertedPayload = &Converted.PackageData[ConvertedHeader.Summary.HeaderSize as usize..];
        let ExpectedPayload = if OriginalPayload == LegacyBundle.Uexp.as_slice()
        {
            &OriginalPayload[..OriginalPayload.len() - size_of::<u32>()]
        }
        else
        {
            OriginalPayload
        };
        assert_eq!(ConvertedPayload.len(), ExpectedPayload.len(), "Export payload byte length mismatch for {PackageName}");
        assert_eq!(ConvertedPayload, ExpectedPayload, "Export payload bytes differ for {PackageName}");
    }

    Ok(())
}

/*
================
Helpers
================
*/

fn CompareZenHeaders(Original: &FZenPackageHeader, Converted: &FZenPackageHeader, PackageName: &str)
{
    assert_eq!(Converted.bIsUnversioned, Original.bIsUnversioned, "bIsUnversioned mismatch for {PackageName}");
    assert_eq!(Converted.VersioningInfo, Original.VersioningInfo, "VersioningInfo mismatch for {PackageName}");
    assert_eq!(Converted.Summary.PackageFlags, Original.Summary.PackageFlags, "PackageFlags mismatch for {PackageName}");
    assert_eq!(Converted.Summary.Name, Original.Summary.Name, "Summary.Name mismatch for {PackageName}");
    assert_eq!(Converted.NameMap, Original.NameMap, "NameMap mismatch for {PackageName}");
    assert_eq!(Converted.BulkData, Original.BulkData, "BulkData mismatch for {PackageName}");
    assert_eq!(Converted.ImportedPackageNames, Original.ImportedPackageNames, "ImportedPackageNames mismatch for {PackageName}");
    assert_eq!(Converted.ImportedPackages, Original.ImportedPackages, "ImportedPackages mismatch for {PackageName}");
    assert_eq!(Converted.ImportedPublicExportHashes, Original.ImportedPublicExportHashes, "ImportedPublicExportHashes mismatch for {PackageName}");
    assert_eq!(Converted.ImportMap, Original.ImportMap, "ImportMap mismatch for {PackageName}");
    assert_eq!(Converted.ExportMap, Original.ExportMap, "ExportMap mismatch for {PackageName}");
    assert_eq!(Converted.ExportBundleHeaders, Original.ExportBundleHeaders, "ExportBundleHeaders mismatch for {PackageName}");
    assert_eq!(Converted.ExportBundleEntries, Original.ExportBundleEntries, "ExportBundleEntries mismatch for {PackageName}");
    assert_eq!(Converted.DependencyBundleHeaders, Original.DependencyBundleHeaders, "DependencyBundleHeaders mismatch for {PackageName}");
    assert_eq!(Converted.DependencyBundleEntries, Original.DependencyBundleEntries, "DependencyBundleEntries mismatch for {PackageName}");
    assert_eq!(Converted.InternalDependencyArcs, Original.InternalDependencyArcs, "InternalDependencyArcs mismatch for {PackageName}");
    assert_eq!(Converted.ExternalPackageDependencies, Original.ExternalPackageDependencies, "ExternalPackageDependencies mismatch for {PackageName}");
}
