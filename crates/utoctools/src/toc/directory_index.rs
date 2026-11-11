use std::io::{Cursor, Read, Seek, Write};
use anyhow::{ensure, Result};
use crate::io::{BinaryReader, BinaryWriter};

/*
================
EntryIndex
================
*/

type EntryIndex = usize;

/*
================
FIoDirectoryIndexResource
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FIoDirectoryIndexResource
{
    MountPoint: String,
    DirectoryEntries: Vec<FIoDirectoryIndexEntry>,
    FileEntries: Vec<FIoFileIndexEntry>,
    StringTable: Vec<String>,
}

impl FIoDirectoryIndexResource
{

pub fn New(MountPoint: &str) -> Self // TODO: Unused
{
    let mut DirectoryIndex = Self::default();
    DirectoryIndex.SetMountPoint(MountPoint);
    DirectoryIndex
}
    
pub fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let MountPoint = Ar.ReadFString()?;
    let DirectoryEntries = Ar.ReadTArray(FIoDirectoryIndexEntry::Read)?;
    let FileEntries = Ar.ReadTArray(FIoFileIndexEntry::Read)?;
    let StringTable = Ar.ReadTArray(BinaryReader::ReadFString)?;

    Ok(Self
    {
        MountPoint,
        DirectoryEntries,
        FileEntries,
        StringTable,
    })
}

pub fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    if !self.FileEntries.is_empty()
    {
        Ar.WriteFString(&self.MountPoint)?;
        Ar.WriteTArray(&self.DirectoryEntries, FIoDirectoryIndexEntry::Write)?;
        Ar.WriteTArray(&self.FileEntries, FIoFileIndexEntry::Write)?;
        Ar.WriteTArray(&self.StringTable, |Str, Ar| Ar.WriteFString(Str))?;
    }

    Ok(())
}
    
pub fn FromBytes(Bytes: &[u8]) -> Result<Self>
{
    if Bytes.is_empty()
    {
        return Ok(Self::default())
    }

    let mut Reader = BinaryReader::New(Cursor::new(Bytes))?;
    Self::Read(&mut Reader)
}
    
pub fn ToBytes(&self) -> Result<Vec<u8>>
{
    let mut Buffer = Vec::new();
    let mut Writer = BinaryWriter::New(Cursor::new(&mut Buffer));
    self.Write(&mut Writer)?;
    Ok(Buffer)
}

pub fn MountPoint(&self) -> &str
{
    &self.MountPoint
}

pub fn SetMountPoint(&mut self, MountPoint: &str)
{
    self.MountPoint.clear();
    self.MountPoint.push_str(MountPoint);
    
    if !self.MountPoint.is_empty() && !self.MountPoint.ends_with('/')
    {
        self.MountPoint.push('/');
    }
}

pub fn ForEachFile<F>(&self, mut Visitor: F)
where
    F: FnMut(String, u32),
{
    if !self.DirectoryEntries.is_empty()
    {
        let mut PathStack = Vec::new();
        self.VisitDirectory(self.Root(), &mut PathStack, &mut Visitor);
    }
}

pub fn AddFile(&mut self, Path: &str, UserData: u32)
{
    let mut Components = Path.split('/').filter(|s| !s.is_empty());

    let Some(FileName) = Components.next_back() else
    {
        return;
    };

    let mut DirIndex = self.EnsureRoot();
    for DirName in Components
    {
        DirIndex = self.GetOrCreateDir(DirIndex, DirName);
    }

    let FileIndex = self.GetOrCreateFile(DirIndex, FileName);
    self.FileEntries[FileIndex].UserData = UserData;
}

fn Root(&self) -> EntryIndex
{
    0
}

fn EnsureRoot(&mut self) -> EntryIndex
{
    if self.DirectoryEntries.is_empty()
    {
        self.DirectoryEntries.push(FIoDirectoryIndexEntry::default());
    }

    self.Root()
}

fn GetOrCreateName(&mut self, Name: &str) -> EntryIndex
{
    if let Some(Index) = self.StringTable.iter().position(|s| s == Name)
    {
        return Index;
    }

    let NewIndex = self.StringTable.len();
    self.StringTable.push(Name.to_string());
    NewIndex
}

fn GetOrCreateDir(&mut self, Parent: EntryIndex, Name: &str) -> EntryIndex
{
    let ParentDir = &self.DirectoryEntries[Parent];

    let mut DirIndex = ParentDir.FirstChildEntry;
    let mut LastDirIndex = None;
    while let Some(Index) = DirIndex
    {
        let Dir = &self.DirectoryEntries[Index];

        if let Some(DirName) = Dir.Name && self.StringTable[DirName] == Name
        {
            return Index;
        }

        LastDirIndex = DirIndex;
        DirIndex = Dir.NextSiblingEntry;
    }

    let NewDirName = self.GetOrCreateName(Name);
    let NewDir = FIoDirectoryIndexEntry
    {
        Name: Some(NewDirName),
        FirstChildEntry: None,
        NextSiblingEntry: None,
        FirstFileEntry: None,
    };
    let NewDirIndex = self.DirectoryEntries.len();
    self.DirectoryEntries.push(NewDir);

    if let Some(LastDirIndex) = LastDirIndex
    {
        self.DirectoryEntries[LastDirIndex].NextSiblingEntry = Some(NewDirIndex);
    }
    else
    {
        self.DirectoryEntries[Parent].FirstChildEntry = Some(NewDirIndex);
    }

    NewDirIndex
}

fn GetOrCreateFile(&mut self, Parent: EntryIndex, Name: &str) -> EntryIndex
{
    let ParentDir = &self.DirectoryEntries[Parent];

    let mut FileIndex = ParentDir.FirstFileEntry;
    let mut LastFileIndex = None;
    while let Some(Index) = FileIndex
    {
        let File = &self.FileEntries[Index];

        if self.StringTable[File.Name] == Name
        {
            return Index;
        }

        LastFileIndex = FileIndex;
        FileIndex = File.NextFileEntry;
    }

    let NewFileName = self.GetOrCreateName(Name);
    let NewFile = FIoFileIndexEntry
    {
        Name: NewFileName,
        NextFileEntry: None,
        UserData: 0,
    };
    let NewFileIndex = self.FileEntries.len();
    self.FileEntries.push(NewFile);

    if let Some(Index) = LastFileIndex
    {
        self.FileEntries[Index].NextFileEntry = Some(NewFileIndex);
    }
    else
    {
        self.DirectoryEntries[Parent].FirstFileEntry = Some(NewFileIndex);
    }

    NewFileIndex
}

fn VisitDirectory<'a, F>(&'a self, DirIndex: EntryIndex, PathStack: &mut Vec<&'a str>, Visitor: &mut F)
where
    F: FnMut(String, u32),
{
    let Dir = &self.DirectoryEntries[DirIndex];
    if let Some(NameIndex) = Dir.Name
    {
        PathStack.push(&self.StringTable[NameIndex]);
    }

    let mut FileIndex = Dir.FirstFileEntry;
    while let Some(Index) = FileIndex
    {
        let File = &self.FileEntries[Index];
        PathStack.push(&self.StringTable[File.Name]);
        Visitor(PathStack.join("/"), File.UserData);
        PathStack.pop();
        FileIndex = File.NextFileEntry;
    }

    let mut ChildDirIndex = Dir.FirstChildEntry;
    while let Some(Index) = ChildDirIndex
    {
        let ChildDir = &self.DirectoryEntries[Index];
        self.VisitDirectory(Index, PathStack, Visitor);
        ChildDirIndex = ChildDir.NextSiblingEntry;
    }

    if Dir.Name.is_some()
    {
        PathStack.pop();
    }
}

} // impl FIoDirectoryIndexResource

/*
================
FIoDirectoryIndexEntry
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct FIoDirectoryIndexEntry
{
    Name: Option<EntryIndex>,
    FirstChildEntry: Option<EntryIndex>,
    NextSiblingEntry: Option<EntryIndex>,
    FirstFileEntry: Option<EntryIndex>,
}

impl FIoDirectoryIndexEntry
{

fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let Name = Ar.ReadOptionalIndex()?;
    let FirstChildEntry = Ar.ReadOptionalIndex()?;
    let NextSiblingEntry = Ar.ReadOptionalIndex()?;
    let FirstFileEntry = Ar.ReadOptionalIndex()?;

    Ok(Self
    {
        Name,
        FirstChildEntry,
        NextSiblingEntry,
        FirstFileEntry,
    })
}

fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteOptionalIndex(self.Name)?;
    Ar.WriteOptionalIndex(self.FirstChildEntry)?;
    Ar.WriteOptionalIndex(self.NextSiblingEntry)?;
    Ar.WriteOptionalIndex(self.FirstFileEntry)?;

    Ok(())
}

} // impl FIoDirectoryIndexEntry

/*
================
FIoFileIndexEntry
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct FIoFileIndexEntry
{
    Name: EntryIndex,
    NextFileEntry: Option<EntryIndex>,
    UserData: u32,
}

impl FIoFileIndexEntry
{

fn Read<R: Read + Seek>(Ar: &mut BinaryReader<R>) -> Result<Self>
{
    let Name = Ar.ReadIndex()?;
    let NextFileEntry = Ar.ReadOptionalIndex()?;
    let UserData = Ar.ReadU32()?;

    Ok(Self
    {
        Name,
        NextFileEntry,
        UserData,
    })
}

fn Write<W: Write + Seek>(&self, Ar: &mut BinaryWriter<W>) -> Result<()>
{
    Ar.WriteIndex(self.Name)?;
    Ar.WriteOptionalIndex(self.NextFileEntry)?;
    Ar.WriteU32(self.UserData)?;

    Ok(())
}

} // impl FIoFileIndexEntry

/*
================
Serialization helpers
================
*/

const NONE_INDEX: u32 = u32::MAX;

impl<R: Read + Seek> BinaryReader<R>
{

fn ReadIndex(&mut self) -> Result<EntryIndex>
{
    let Raw = self.ReadU32()?;
    ensure!(Raw != NONE_INDEX, "Index must not be None (0x{NONE_INDEX:X})");
    Ok(Raw as EntryIndex)
}

fn ReadOptionalIndex(&mut self) -> Result<Option<EntryIndex>>
{
    match self.ReadU32()?
    {
        NONE_INDEX => Ok(None),
        Value => Ok(Some(Value as EntryIndex)),
    }
}

} // impl<R: Read + Seek> BinaryReader<R>

impl<W: Write + Seek> BinaryWriter<W>
{

fn WriteIndex(&mut self, Value: EntryIndex) -> Result<()>
{
    let Raw = u32::try_from(Value)?;
    ensure!(Raw != NONE_INDEX, "Index must not be None (0x{NONE_INDEX:X})");
    self.WriteU32(Raw)
}

fn WriteOptionalIndex(&mut self, Value: Option<EntryIndex>) -> Result<()>
{
    match Value
    {
        Some(Index) => self.WriteIndex(Index),
        None => self.WriteU32(NONE_INDEX),
    }
}

} // impl<W: Write + Seek> BinaryWriter<W>
