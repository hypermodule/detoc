use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::common::FGuid;
use detoc::io::FAesKey;
use detoc::container::{FContainerOptions, FIoStoreContainer, FIoStoreEnvironment};
use crate::common::FVersionArg;

#[derive(Args, Debug)]
pub struct FInfoArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Path: PathBuf,

    #[command(flatten)]
    pub VersionArg: FVersionArg,
}

pub fn Run(Args: &FInfoArgs, AesKeys: HashMap<FGuid, FAesKey>, Out: &mut impl Write) -> Result<()>
{
    let Options = FContainerOptions { AesKeys, ParseContainerHeader: Some(Args.VersionArg.Version) };
    let bIsDirectory = Args.Path.is_dir();

    let Env = FIoStoreEnvironment::Open(&Args.Path, &Options)?;

    if bIsDirectory
    {
        writeln!(Out, "VIRTUAL")?;
        writeln!(Out, "  child containers ({}):", Env.Containers.len())?;

        for Container in &Env.Containers
        {
            PrintContainerInfo(Container, 2, Out)?;
        }
    }
    else if let Some(Container) = Env.Containers.first()
    {
        PrintContainerInfo(Container, 0, Out)?;
    }

    Ok(())
}

pub fn PrintContainerInfo(Container: &FIoStoreContainer, Depth: usize, Out: &mut impl Write) -> Result<()>
{
    let Indent = "  ".repeat(Depth);
    let ChildIndent = "  ".repeat(Depth + 1);

    writeln!(Out, "{}{}", Indent, Container.Name)?;
    writeln!(Out, "{}ContainerId: 0x{:X}", ChildIndent, Container.Toc.ContainerId.Raw())?;
    writeln!(Out, "{}ContainerFlags: {:?}", ChildIndent, Container.Toc.ContainerFlags)?;
    writeln!(Out, "{}Version: {} ({:?})", ChildIndent, Container.Toc.Version as u8, Container.Toc.Version)?;

    let MountPoint = Container.Toc.DirectoryIndex.MountPoint();
    if !MountPoint.is_empty()
    {
        writeln!(Out, "{}MountPoint: {}", ChildIndent, MountPoint)?;
    }

    writeln!(Out, "{}Chunks: {}", ChildIndent, Container.Toc.ChunkIds.len())?;
    writeln!(Out, "{}Packages: {}", ChildIndent, Container.Packages().count())?;
    writeln!(Out, "{}ContainerHeaderVersion: {:?}", ChildIndent, Container.ContainerHeaderVersion())?;
    writeln!(Out, "{}CompressionMethods: {:?}", ChildIndent, Container.Toc.CompressionMethods)?;

    writeln!(Out, "{}Partitions: {}", ChildIndent, Container.Toc.PartitionCount)?;
    if Container.Toc.PartitionCount > 1
    {
        writeln!(Out, "{}PartitionSize: {}", ChildIndent, Container.Toc.PartitionSize)?;
    }

    Ok(())
}
