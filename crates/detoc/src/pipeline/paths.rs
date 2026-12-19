use std::path::{Component, Path, PathBuf};
use anyhow::{Context, Result, bail, ensure};

/*
================
Path normalization
================
*/

pub fn NormalizeChunkPath(RawPath: &str) -> Result<PathBuf>
{
    let mut Out = PathBuf::with_capacity(RawPath.len());
    let mut bSeenNormalSegment = false;

    for Segment in RawPath.split(['/', '\\'])
    {
        match Segment
        {
            "" | "." =>
            {
                continue;
            }
            ".." =>
            {
                if bSeenNormalSegment
                {
                    bail!("Chunk path contains interior '..': {:?}", RawPath);
                }

                continue; // Skip leading ".." segments (e.g. "../../../")
            }
            _ =>
            {
                if Segment.contains(':')
                {
                    bail!("Chunk path contains invalid character ':': {:?}", RawPath);
                }

                let mut Components = Path::new(Segment).components();
                match (Components.next(), Components.next())
                {
                    (Some(Component::Normal(_)), None) =>
                    {
                        Out.push(Segment);
                        bSeenNormalSegment = true;
                    }
                    _ =>
                    {
                        bail!("Chunk path contains invalid segment '{:?}': {:?}", Segment, RawPath);
                    }
                }
            }
        }
    }

    ensure!(!Out.as_os_str().is_empty(), "Chunk path {:?} normalized to an empty path", RawPath);

    Ok(Out)
}

pub fn NormalizeMountPoint(MountPoint: &str) -> String
{
    let mut Normalized = MountPoint.replace('\\', "/");

    if !Normalized.is_empty() && !Normalized.ends_with('/')
    {
        Normalized.push('/');
    }

    Normalized
}

pub fn ReplaceExtension(SlashPath: &str, NewExt: &str) -> Result<String>
{
    let DotPos = SlashPath.rfind('.')
        .with_context(|| format!("Path '{}' has no extension", SlashPath))?;

    if let Some(LastSlashPos) = SlashPath.rfind('/') && DotPos < LastSlashPos
    {
        bail!("Path '{}' has no file extension", SlashPath);
    }

    Ok(format!("{}.{}", &SlashPath[..DotPos], NewExt))
}

/*
================
Path filtering
================
*/

#[derive(Debug, Clone, Default)]
pub struct FPathFilter
{
    Patterns: Vec<String>,
}

impl FPathFilter
{

pub fn New<S: AsRef<str>>(Filters: &[S]) -> Self
{
    let Patterns = Filters
        .iter()
        .map(|Filter| Filter.as_ref().replace('\\', "/").to_ascii_lowercase())
        .collect();

    Self { Patterns }
}

pub fn IsEmpty(&self) -> bool
{
    self.Patterns.is_empty()
}

pub fn Matches(&self, Path: &str) -> bool
{
    if self.Patterns.is_empty()
    {
        return true;
    }

    let LowerPath = Path.replace('\\', "/").to_ascii_lowercase();
    self.Patterns.iter().any(|Pattern| LowerPath.contains(Pattern.as_str()))
}

} // impl FPathFilter

pub fn MatchesAnyFilter<S: AsRef<str>>(Path: &str, Filters: &[S]) -> bool
{
    FPathFilter::New(Filters).Matches(Path)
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
use rstest::rstest;

#[rstest]
#[case("../../../Game/Content/Foo.uasset", PathBuf::from("Game/Content/Foo.uasset"))]
#[case("../../../../Game/Plugins/DLC/Content/Bar.uasset", PathBuf::from("Game/Plugins/DLC/Content/Bar.uasset"))]
#[case("../Foo.uasset", PathBuf::from("Foo.uasset"))]
#[case("/Foo/Bar.uasset", PathBuf::from("Foo/Bar.uasset"))]
#[case("Foo/Bar.uasset", PathBuf::from("Foo/Bar.uasset"))]
#[case("..\\..\\Game\\Foo.uasset", PathBuf::from("Game/Foo.uasset"))]
fn TestNormalizeChunkPathPositive(#[case] RawPath: &str, #[case] Expected: PathBuf) -> Result<()>
{
    let Actual = NormalizeChunkPath(RawPath)?;
    assert_eq!(Actual, Expected);

    Ok(())
}

#[rstest]
#[case("../../../Game/../Escape.uasset")]
#[case("../../../")]
#[case("../../..")]
#[case("")]
#[case("C:/Documents/Foo.uasset")]
fn TestNormalizeChunkPathNegative(#[case] RawPath: &str) -> Result<()>
{
    let Actual = NormalizeChunkPath(RawPath);
    assert!(Actual.is_err());

    Ok(())
}

} // mod Tests
