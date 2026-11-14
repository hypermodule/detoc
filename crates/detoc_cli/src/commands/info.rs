use std::io::Write;
use std::path::PathBuf;
use anyhow::Result;
use clap::Args;
use detoc::container::{FIoStoreContainer, FIoStoreEnvironment};

#[derive(Args, Debug)]
pub struct InfoArgs
{
    #[arg(index = 1, value_name = "PATH")]
    pub Path: PathBuf,
}

pub fn Run(Env: &FIoStoreEnvironment, bIsDirectory: bool, Out: &mut impl Write) -> Result<()>
{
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

    Ok(())
}
