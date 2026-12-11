use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use anyhow::{bail, Context, Result, ensure};
use rayon::iter::{ParallelIterator, IntoParallelRefIterator};
use crate::io::FBinaryReader;
use crate::container::FIoStoreEnvironment;
use crate::common::{EIoChunkType, FIoChunkId, FMappedName, FPackageFileVersion, FPackageId};
use crate::zen::{FPackageObjectIndex, FZenPackageHeader, FZenPackageSummary, FScriptObjectStore, FScriptObjectEntry};

/*
================
FZenPackageContext
================
*/

#[derive(Debug)]
pub struct FZenPackageContext<'a>
{
    pub Env: &'a FIoStoreEnvironment,
    pub PackageFileVersion: FPackageFileVersion,
    pub ScriptObjectStore: FScriptObjectStore,
    ScriptObjectClasses: HashSet<FPackageObjectIndex>,
    // RedirectedId -> Header
    Headers: HashMap<FPackageId, FZenPackageHeader>,
    LoadErrors: HashMap<FPackageId, String>,
}

impl<'a> FZenPackageContext<'a>
{

pub fn Build(
    Env: &'a FIoStoreEnvironment,
    PackageFileVersion: FPackageFileVersion,
    Targets: &[FPackageId]
) -> Result<Self>
{
    let ScriptObjectStore = Env.ReadScriptObjects()?;
    let ScriptObjectClasses: HashSet<FPackageObjectIndex> = ScriptObjectStore
        .Entries()
        .iter()
        .filter_map(|Obj| (!Obj.CdoClassIndex.IsNull()).then_some(Obj.CdoClassIndex))
        .collect();

    let ReachableIds = Env.GatherTransitiveDependencies(Targets);

    let Loaded: Vec<(FPackageId, Result<FZenPackageHeader>)> = ReachableIds
        .par_iter()
        .map(|&RedirectedId| (RedirectedId, Env.ReadHeader(RedirectedId, PackageFileVersion)))
        .collect();

    let mut Headers = HashMap::with_capacity(Loaded.len());
    let mut LoadErrors = HashMap::new();
    for (RedirectedId, Entry) in Loaded
    {
        match Entry
        {
            Ok(Header) => { Headers.insert(RedirectedId, Header); }
            Err(LoadError) => { LoadErrors.insert(RedirectedId, format!("{:#}", LoadError)); }
        }
    }

    Ok(Self
    {
        Env,
        PackageFileVersion,
        ScriptObjectStore,
        ScriptObjectClasses,
        Headers,
        LoadErrors
    })
}

pub fn TryLookup(&self, PackageId: FPackageId) -> Option<&FZenPackageHeader>
{
    let RedirectedId = self.Env.ResolvePackageRedirect(PackageId);
    self.Headers.get(&RedirectedId)
}

pub fn Lookup(&self, PackageId: FPackageId) -> Result<&FZenPackageHeader>
{
    let RedirectedId = self.Env.ResolvePackageRedirect(PackageId);

    if let Some(Header) = self.Headers.get(&RedirectedId)
    {
        return Ok(Header);
    }

    if let Some(LoadError) = self.LoadErrors.get(&RedirectedId)
    {
        bail!("Failed to load package {:?}: {}", RedirectedId, LoadError);
    }

    bail!("Package {:?} was not loaded in FZenPackageContext", RedirectedId);
}

pub fn FindScriptObject(&self, Index: FPackageObjectIndex) -> Result<&FScriptObjectEntry>
{
    ensure!(Index.IsScriptImport(), "Expected ScriptImport but got {:?}", Index);

    self.ScriptObjectStore
        .Find(Index)
        .with_context(|| format!("Failed to find script object {:?} in ScriptObjectStore", Index))
}

pub fn ResolveScriptObjectName(&self, Name: FMappedName) -> Cow<'_, str>
{
    self.ScriptObjectStore.ResolveName(Name)
}

pub fn IsScriptObjectClass(&self, Index: FPackageObjectIndex) -> bool
{
    self.ScriptObjectClasses.contains(&Index)
}

pub fn TryReadPackageChunk(&self, PackageId: FPackageId, ChunkType: EIoChunkType) -> Result<Option<Vec<u8>>>
{
    let RedirectedId = self.Env.ResolvePackageRedirect(PackageId);
    let ChunkId = FIoChunkId::FromPackageId(RedirectedId, 0, ChunkType);
    self.Env.TryReadChunk(ChunkId)
}

pub fn ReadPackageChunk(&self, PackageId: FPackageId, ChunkType: EIoChunkType) -> Result<Vec<u8>>
{
    self.TryReadPackageChunk(PackageId, ChunkType)?
        .with_context(|| format!("Missing {:?} chunk for package {:?}", ChunkType, PackageId))
}

} // impl<'a> FZenPackageContext<'a>

/*
================
FIoStoreEnvironment helpers
================
*/

impl FIoStoreEnvironment
{

fn GatherTransitiveDependencies(&self, Targets: &[FPackageId]) -> HashSet<FPackageId>
{
    let mut Visited = HashSet::with_capacity(Targets.len());
    let mut Queue = VecDeque::with_capacity(Targets.len());

    for &PackageId in Targets
    {
        let RedirectedId = self.ResolvePackageRedirect(PackageId);

        if Visited.insert(RedirectedId)
        {
            Queue.push_back(RedirectedId);
        }
    }

    while let Some(PackageId) = Queue.pop_front()
    {
        if let Some(StoreEntry) = self.PackageStoreEntry(PackageId)
        {
            for &ImportedId in &StoreEntry.ImportedPackages
            {
                let RedirectedImport = self.ResolvePackageRedirect(ImportedId);

                if Visited.insert(RedirectedImport)
                {
                    Queue.push_back(RedirectedImport);
                }
            }
        }
    }

    Visited
}

fn ReadHeader(&self, RedirectedId: FPackageId, PackageFileVersion: FPackageFileVersion) -> Result<FZenPackageHeader>
{
    let ChunkId = FIoChunkId::FromPackageId(RedirectedId, 0, EIoChunkType::ExportBundleData);

    let Chunk = self.FindChunk(ChunkId)
        .with_context(|| format!("Missing ExportBundleData for package {:?}", RedirectedId))?;

    let ContainerHeaderVersion = Chunk.Container.ContainerHeaderVersion()
        .with_context(|| format!("Failed to get ContainerHeaderVersion for {:?}", Chunk.Container.Name))?;

    let ChunkSize = usize::try_from(Chunk.Size())?;
    let InitialReadSize = Chunk.CompressionBlockSize().max(FZenPackageSummary::MIN_PEEK_BYTES);
    let mut Bytes = Chunk.ReadPrefix(InitialReadSize)?;

    let HeaderSize = FZenPackageSummary::PeekHeaderSize(&Bytes)?;
    ensure!(
        FZenPackageSummary::MIN_PEEK_BYTES <= HeaderSize && HeaderSize <= ChunkSize,
        "Invalid Zen header size {HeaderSize} for package {RedirectedId:?} (chunk size: {ChunkSize})"
    );

    if HeaderSize > Bytes.len()
    {
        Bytes = Chunk.ReadPrefix(HeaderSize)?;
    }

    let mut Reader = FBinaryReader::New(&Bytes[..HeaderSize]);

    let StoreEntry = Chunk.Container.PackageStoreEntry(RedirectedId)
        .or_else(|| self.PackageStoreEntry(RedirectedId));

    FZenPackageHeader::Read(&mut Reader, ContainerHeaderVersion, PackageFileVersion, StoreEntry)
}

} // impl FIoStoreEnvironment
