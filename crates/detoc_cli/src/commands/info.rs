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

    // TODO: Format ContainerId as 0x<HEX> and show toc version number

    writeln!(Out, "{}{}", Indent, Container.Name)?;
    writeln!(Out, "{}container_id: {:x?}", ChildIndent, Container.Toc.ContainerId)?;
    writeln!(Out, "{}container_flags: {:?}", ChildIndent, Container.Toc.ContainerFlags)?;
    writeln!(Out, "{}version: {:?}", ChildIndent, Container.Toc.Version)?;

    let MountPoint = Container.Toc.DirectoryIndex.MountPoint();
    if !MountPoint.is_empty()
    {
        writeln!(Out, "{}mount_point: {}", ChildIndent, MountPoint)?;
    }

    writeln!(Out, "{}chunks: {}", ChildIndent, Container.Toc.ChunkIds.len())?;
    writeln!(Out, "{}packages: {}", ChildIndent, Container.Packages().count())?;
    writeln!(Out, "{}container_header_version: {:?}", ChildIndent, Container.ContainerHeaderVersion())?;
    writeln!(Out, "{}compression_methods: {:?}", ChildIndent, Container.Toc.CompressionMethods)?;

    Ok(())
}
