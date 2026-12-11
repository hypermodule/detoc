use std::path::{Path, PathBuf};
use clap::Args;
use fs_err as fs;
use anyhow::{ensure, Result};
use detoc::common::EngineVersion;
use detoc::toc::FIoStoreTocResource;
use crate::common::EngineVersionParser;

#[derive(Debug, Args)]
pub struct PackArgs
{
    /// Input directory containing cooked legacy assets (.uasset + .uexp)
    #[arg(index = 1, value_name = "INPUT_DIR")]
    pub Input: PathBuf,

    /// Target engine version
    #[arg(
        long = "version",
        ignore_case = true,
        required = true,
        value_parser = EngineVersionParser()
    )]
    pub Version: EngineVersion,

    /// Output .utoc file path (matching .ucas and .pak will be created next to it)
    #[arg(short = 'o', long = "output", default_value = "./DetocOutput.utoc")]
    pub Output: PathBuf,

    /// Only pack assets whose relative path contains SUBSTRING
    #[arg(short = 'f', long = "filter", value_name = "SUBSTRING")]
    pub Filters: Vec<String>,
    
    /// Container mount point
    #[arg(long = "mount-point", default_value = FIoStoreTocResource::DEFAULT_MOUNT_POINT)]
    pub MountPoint: String,
    
    /// Run full pack logic but without writing anything to disk (useful for debugging detoc)
    #[arg(long = "dry-run")]
    pub bDryRun: bool,

    /// Disable parallel packing (useful for debugging detoc)
    #[arg(long = "no-parallel")]
    pub bNoParallel: bool,
}

pub fn Run(Args: &PackArgs) -> Result<()>
{
    ensure!(Args.Input.is_dir(), "Input path '{}' is not a directory", Args.Input.display());

    let bUtocOutput = Args.Output.extension().is_some_and(|Extension| Extension.eq_ignore_ascii_case("utoc"));
    ensure!(bUtocOutput, "Output path '{}' must have a .utoc extension", Args.Output.display());

    let MountPoint = {
        let mut Normalized = Args.MountPoint.replace('\\', "/");

        if !Normalized.is_empty() && !Normalized.ends_with('/')
        {
            Normalized.push('/');
        }

        Normalized
    };

    // TODO

    todo!()
}

fn GatherTargets(InputDir: &Path, MountPoint: &str, Filters: &[String]) -> Result<Vec<PackTarget>>
{
    let mut Targets: Vec<PackTarget> = Vec::new();

    let LoweredFilters: Vec<String> = Filters
        .iter()
        .map(|Filter| Filter.replace('\\', "/").to_ascii_lowercase())
        .collect();

    let mut PendingDirs: Vec<PathBuf> = vec![InputDir.to_path_buf()];
    while let Some(Dir) = PendingDirs.pop()
    {
        let ReadDir = fs::read_dir(&Dir)?;
        for Entry in ReadDir
        {
            let Entry = Entry?;
            let AbsPath = Entry.path();

            let FileType = Entry.file_type()?;
            if FileType.is_dir()
            {
                PendingDirs.push(AbsPath);
                continue;
            }
            else if !FileType.is_file()
            {
                continue;
            }

            let bIsAsset = AbsPath
                .extension()
                .is_some_and(|Ext| Ext.eq_ignore_ascii_case("uasset") || Ext.eq_ignore_ascii_case("umap"));

            if !bIsAsset
            {
                continue;
            }

            let RelPath = AbsPath.strip_prefix(InputDir)?.to_path_buf();
            let SlashRelPath = RelPath.to_string_lossy().replace('\\', "/");

            if !LoweredFilters.is_empty()
            {
                let LowerPath = SlashRelPath.to_ascii_lowercase();
                if !LoweredFilters.iter().any(|Pattern| LowerPath.contains(Pattern.as_str()))
                {
                    continue;
                }
            }

            if !AbsPath.with_extension("uexp").is_file()
            {
                continue;
            }

            let MountedPath = format!("{}{}", MountPoint, SlashRelPath);

            Targets.push(PackTarget { AbsPath, RelPath, MountedPath });
        }
    }

    Targets.sort_by(|A, B| A.MountedPath.cmp(&B.MountedPath));

    Ok(Targets)
}

/*
================
PackTarget
================
*/

#[derive(Debug, Clone, PartialEq, Eq)]
struct PackTarget
{
    AbsPath: PathBuf,
    RelPath: PathBuf,
    MountedPath: String,
}
