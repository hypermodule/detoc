use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use anyhow::{bail, Context, Result};
use crate::io::AesKey;
use crate::toc::{FIoStoreTocResource, TocEntryIndex};
use crate::container::{FFilePackageStoreEntry, FIoContainerHeader, FilePool};
use crate::common::{EIoContainerHeaderVersion, EIoStoreTocVersion, FGuid};
use crate::common::{FIoChunkHash, FIoChunkId, FPackageId};

/*
================
FIoStoreEnvironment
================
*/

pub struct FIoStoreEnvironment
{
    pub Containers: Vec<FIoStoreContainer>,
}

impl FIoStoreEnvironment
{

pub fn Open<P: AsRef<Path>>(Path: P, AesKeys: &HashMap<FGuid, AesKey>) -> Result<Self>
{
    let Path = Path.as_ref();

    if Path.is_dir()
    {
        Self::OpenDirectory(Path, AesKeys)
    }
    else
    {
        let Container = FIoStoreContainer::Open(Path, AesKeys)?;
        Ok(Self { Containers: vec![Container] })
    }
}

fn OpenDirectory(Dir: &Path, AesKeys: &HashMap<FGuid, AesKey>) -> Result<Self>
{
    let mut Containers = Vec::new();

    for Entry in fs::read_dir(Dir)?
    {
        let EntryPath = Entry?.path();

        if EntryPath.extension() == Some(OsStr::new("utoc"))
        {
            let Container = FIoStoreContainer::Open(&EntryPath, AesKeys)?;
            Containers.push(Container);
        }
    }

    // Highest priority first
    Containers.sort_by(|A, B| ContainerPriority(&A.Name).cmp(&ContainerPriority(&B.Name)).reverse());

    Ok(Self { Containers })
}

pub fn ReadChunk(&self, ChunkId: FIoChunkId) -> Result<Vec<u8>>
{
    for Container in &self.Containers
    {
        if let Some(&EntryIndex) = Container.Toc.ChunkIdMap.get(&ChunkId)
        {
            return Container.ReadChunkByIndex(EntryIndex);
        }
    }

    bail!("Chunk {:?} not found in any container", ChunkId)
}

/// All chunks across all mounted containers (including overridden duplicates)
pub fn ChunksAll(&self) -> impl Iterator<Item = FChunkInfo<'_>>
{
    self.Containers.iter().flat_map(FIoStoreContainer::Chunks)
}

/// Unique chunks across all mounted containers (highest-priority container wins)
pub fn Chunks(&self) -> impl Iterator<Item = FChunkInfo<'_>>
{
    let mut Seen = HashSet::new();
    self.ChunksAll().filter(move |Chunk| Seen.insert(Chunk.Id()))
}

/// All packages across all mounted containers (including overridden duplicates)
pub fn PackagesAll(&self) -> impl Iterator<Item = FPackageInfo<'_>>
{
    self.Containers.iter().flat_map(FIoStoreContainer::Packages)
}

/// Unique packages across all mounted containers (highest-priority container wins)
pub fn Packages(&self) -> impl Iterator<Item = FPackageInfo<'_>>
{
    let mut Seen = HashSet::new();
    self.PackagesAll().filter(move |Package| Seen.insert(Package.Id))
}

pub fn PackageStoreEntry(&self, PackageId: FPackageId) -> Option<&FFilePackageStoreEntry>
{
    self.Containers.iter().find_map(|Container| Container.PackageStoreEntry(PackageId))
}

pub fn LookupPackageRedirect(&self, SourcePackageId: FPackageId) -> Option<FPackageId>
{
    self.Containers.iter().find_map(|Container| Container.LookupPackageRedirect(SourcePackageId))
}

pub fn HasChunk(&self, ChunkId: FIoChunkId) -> bool
{
    self.Containers.iter().any(|Container| Container.HasChunk(ChunkId))
}

pub fn ChunkPath(&self, ChunkId: FIoChunkId) -> Option<String>
{
    self.Containers.iter().find_map(|Container| Container.ChunkPath(ChunkId))
}

} // impl FIoStoreEnvironment

/*
================
FIoStoreContainer
================
*/

pub struct FIoStoreContainer
{
    pub Name: String,
    pub Toc: FIoStoreTocResource,
    pub Cas: FilePool,
    pub ContainerHeader: Option<FIoContainerHeader>,
}

impl FIoStoreContainer
{

pub fn Open<P: AsRef<Path>>(TocPath: P, AesKeys: &HashMap<FGuid, AesKey>) -> Result<Self>
{
    let TocPath = TocPath.as_ref();

    let Name = TocPath
        .file_stem()
        .context("Failed to get container name")?
        .to_string_lossy()
        .into_owned();

    let Toc = FIoStoreTocResource::ReadFromFile(TocPath, AesKeys)?;

    let Cas = FilePool::New(TocPath.with_extension("ucas"), rayon::max_num_threads())?;

    let HeaderChunkId = FIoChunkId::FromContainerId(Toc.ContainerId);
    let ContainerHeader = match Toc.ChunkIdMap.get(&HeaderChunkId)
    {
        Some(&EntryIndex) =>
        {
            let Data = Toc.ReadChunk(Cas.Acquire()?.Reader(), EntryIndex)?;
            let Header = FIoContainerHeader::FromBytes(&Data).context("Failed to parse container header")?;
            Some(Header)
        }
        None => None,
    };

    Ok(Self { Name, Toc, Cas, ContainerHeader })
}

pub fn ReadChunkByIndex(&self, EntryIndex: TocEntryIndex) -> Result<Vec<u8>>
{
    let mut CasFile = self.Cas.Acquire()?;

    self.Toc
        .ReadChunk(CasFile.Reader(), EntryIndex)
        .with_context(|| format!("Failed to read chunk {} from container {:?}", EntryIndex, self.Name))
}

pub fn ReadChunk(&self, ChunkId: FIoChunkId) -> Result<Vec<u8>>
{
    let EntryIndex = self.Toc.ChunkIdMap
        .get(&ChunkId)
        .with_context(|| format!("Container {:?} does not contain chunk {:?}", self.Name, ChunkId))?;

    self.ReadChunkByIndex(*EntryIndex)
}

pub fn Chunks(&self) -> impl Iterator<Item = FChunkInfo<'_>>
{
    (0..self.Toc.ChunkIds.len()).map(move |EntryIndex| FChunkInfo { Container: self, EntryIndex })
}

pub fn Packages(&self) -> impl Iterator<Item = FPackageInfo<'_>>
{
    self.ContainerHeader
        .iter()
        .flat_map(|Header| Header.PackageIds())
        .map(move |Id| FPackageInfo { Container: self, Id })
}

pub fn PackageStoreEntry(&self, PackageId: FPackageId) -> Option<&FFilePackageStoreEntry>
{
    self.ContainerHeader.as_ref()?.GetStoreEntry(PackageId)
}

pub fn LookupPackageRedirect(&self, SourcePackageId: FPackageId) -> Option<FPackageId>
{
    self.ContainerHeader.as_ref()?.LookupPackageRedirect(SourcePackageId)
}

pub fn ContainerFileVersion(&self) -> EIoStoreTocVersion
{
    self.Toc.Version
}

pub fn ContainerHeaderVersion(&self) -> Option<EIoContainerHeaderVersion>
{
    self.ContainerHeader.as_ref().map(|Header| Header.Version)
}

pub fn HasChunk(&self, ChunkId: FIoChunkId) -> bool
{
    self.Toc.ChunkIdMap.contains_key(&ChunkId)
}

pub fn ChunkPath(&self, ChunkId: FIoChunkId) -> Option<String>
{
    self.Toc.MountedPath(&ChunkId)
}

} // impl FIoStoreContainer

/*
================
FChunkInfo
================
*/

#[derive(Clone, Copy)]
pub struct FChunkInfo<'a>
{
    pub Container: &'a FIoStoreContainer,
    pub EntryIndex: TocEntryIndex,
}

impl<'a> FChunkInfo<'a>
{

pub fn Id(&self) -> FIoChunkId
{
    self.Container.Toc.ChunkIds[self.EntryIndex]
}

pub fn Size(&self) -> u64
{
    self.Container.Toc.ChunkOffsetLengths[self.EntryIndex].Length()
}

pub fn Hash(&self) -> &'a FIoChunkHash
{
    self.Container.Toc.ChunkMetas[self.EntryIndex].ChunkHash()
}

pub fn HashBytes(&self) -> &[u8]
{
    let Hash = self.Hash();

    if self.Container.Toc.Version >= EIoStoreTocVersion::ReplaceIoChunkHashWithIoHash
    {
        Hash.AsBytes::<20>()
    }
    else
    {
        Hash.AsBytes::<32>()
    }
}

pub fn Path(&self) -> Option<String>
{
    self.Container.ChunkPath(self.Id())
}

pub fn ReadBytes(&self) -> Result<Vec<u8>>
{
    self.Container.ReadChunkByIndex(self.EntryIndex)
}

} // impl<'a> FChunkInfo<'a>

/*
================
FPackageInfo
================
*/

#[derive(Clone, Copy)]
pub struct FPackageInfo<'a>
{
    pub Id: FPackageId,
    pub Container: &'a FIoStoreContainer,
}

/*
================
Helpers
================
*/

fn ContainerPriority(FullName: &str) -> (bool, u32, &str)
{
    if FullName == "global"
    {
        return (true, 0, FullName);
    }

    let bIsGlobal = false;

    let Some(WithoutP) = FullName.strip_suffix("_P") else
    {
        return (bIsGlobal, 0, FullName);
    };

    if let Some((Base, VerStr)) = WithoutP.rsplit_once('_') && let Ok(Version) = VerStr.parse::<u32>()
    {
        return (bIsGlobal, Version + 2, Base);
    }

    (bIsGlobal, 1, WithoutP)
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

#[test]
fn TestContainerPriority()
{
    let mut Containers = [
        "pakchunk0-Windows",
        "pakchunk10-Windows",
        "pakchunk11-Windows",
        "pakchunk12-Windows",
        "pakchunk13-Windows",
        "pakchunk14-Windows",
        "pakchunk15-Windows",
        "global",
        "pakchunk16-Windows",
        "pakchunk17-Windows",
        "pakchunk1optional-Windows",
        "pakchunk1-Windows",
        "pakchunk8-Windows_1_P",
        "pakchunk3-Windows",
        "pakchunk8-Windows_P",
        "pakchunk6-Windows",
        "pakchunk0optional-Windows",
        "pakchunk9-Windows",
        "pakchunk8-Windows_0_P",
        "pakchunk4-Windows",
        "pakchunk2-Windows",
        "pakchunk5-Windows",
        "pakchunk7-Windows",
    ];

    Containers.sort_by(|A, B| ContainerPriority(A).cmp(&ContainerPriority(B)).reverse());

    assert_eq!(
        Containers,
        [
            "global",
            "pakchunk8-Windows_1_P",
            "pakchunk8-Windows_0_P",
            "pakchunk8-Windows_P",
            "pakchunk9-Windows",
            "pakchunk7-Windows",
            "pakchunk6-Windows",
            "pakchunk5-Windows",
            "pakchunk4-Windows",
            "pakchunk3-Windows",
            "pakchunk2-Windows",
            "pakchunk1optional-Windows",
            "pakchunk17-Windows",
            "pakchunk16-Windows",
            "pakchunk15-Windows",
            "pakchunk14-Windows",
            "pakchunk13-Windows",
            "pakchunk12-Windows",
            "pakchunk11-Windows",
            "pakchunk10-Windows",
            "pakchunk1-Windows",
            "pakchunk0optional-Windows",
            "pakchunk0-Windows",
        ]
    );
}

}
