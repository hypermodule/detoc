use anyhow::{bail, Context, Result, ensure};
use crate::conversion::FZenPackageContext;
use crate::zen::{FExportMapEntry, FPackageImportReference, FPackageObjectIndex, FZenPackageHeader};

/*
================
Constants used for conversion
================
*/

pub const CORE_OBJECT_PACKAGE_NAME: &str = "/Script/CoreUObject";
pub const PACKAGE_CLASS_NAME: &str = "Package";
pub const CLASS_CLASS_NAME: &str = "Class";
pub const OBJECT_CLASS_NAME: &str = "Object";
pub const PRESTREAM_PACKAGE_CLASS_NAME: &str = "PrestreamPackage";

/*
================
ResolvedZenImport
================
*/

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ResolvedZenImport
{
    ClassPackage: String,
    ClassName: String,
    ObjectName: String,
    Outer: Option<Box<ResolvedZenImport>>,
}

impl ResolvedZenImport
{

fn Package(ObjectName: impl Into<String>) -> Self
{
    Self
    {
        ClassPackage: CORE_OBJECT_PACKAGE_NAME.to_string(),
        ClassName: PACKAGE_CLASS_NAME.to_string(),
        ObjectName: ObjectName.into(),
        Outer: None,
    }
}

fn Native(ClassName: &str, ObjectName: impl Into<String>, Outer: Self) -> Self
{
    Self
    {
        ClassPackage: CORE_OBJECT_PACKAGE_NAME.to_string(),
        ClassName: ClassName.to_string(),
        ObjectName: ObjectName.into(),
        Outer: Some(Box::new(Outer)),
    }
}

fn WithClass(Class: Self, ObjectName: impl Into<String>, Outer: Self) -> Result<Self>
{
    let ClassPackage = Class.Outer
        .with_context(|| format!("Expected class '{}' to have an outer UPackage", Class.ObjectName))?;

    ensure!(
        ClassPackage.Outer.is_none(),
        "Expected outer of class '{}' to be a top-level UPackage but got {:?}",
        Class.ObjectName, ClassPackage
    );

    Ok(Self
    {
        ClassPackage: ClassPackage.ObjectName,
        ClassName: Class.ObjectName,
        ObjectName: ObjectName.into(),
        Outer: Some(Box::new(Outer)),
    })
}

} // impl ResolvedZenImport

fn ResolveZenObject(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Index: FPackageObjectIndex,
    bTreatNullAsPackage: bool,
) -> Result<ResolvedZenImport>
{
    match Index
    {
        FPackageObjectIndex::ScriptImport(_) => ResolveScriptImport(Ctx, Index),
        FPackageObjectIndex::PackageImport(Ref) => ResolvePackageImport(Ctx, Header, Ref),
        FPackageObjectIndex::Export(ExportIndex) =>
        {
            let Export = Header.ExportMap
                .get(ExportIndex as usize)
                .with_context(|| format!("Export index {} out of bounds in {}", ExportIndex, Header.PackageName()))?;

            ResolvePackageExport(Ctx, Header, Export)
        }
        FPackageObjectIndex::Null =>
        {
            if bTreatNullAsPackage
            {
                Ok(ResolvedZenImport::Package(Header.PackageName()))
            }
            else
            {
                bail!("Unexpected Null FPackageObjectIndex in package {}", Header.PackageName());
            }
        }
    }
}

fn ResolveScriptImport(Ctx: &FZenPackageContext, Index: FPackageObjectIndex) -> Result<ResolvedZenImport>
{
    let ScriptObj = Ctx.FindScriptObject(Index)?;
    let ObjectName = Ctx.ResolveScriptObjectName(ScriptObj.ObjectName);

    if ScriptObj.OuterIndex.IsNull()
    {
        return Ok(ResolvedZenImport::Package(ObjectName));
    }

    let Outer = ResolveScriptImport(Ctx, ScriptObj.OuterIndex)?;

    if Ctx.IsScriptObjectClass(Index)
    {
        return Ok(ResolvedZenImport::Native(CLASS_CLASS_NAME, ObjectName, Outer));
    }

    if Outer.Outer.is_none() && ObjectName.starts_with("Default__") && !ScriptObj.CdoClassIndex.IsNull() // CDO
    {
        let Class = ResolveScriptImport(Ctx, ScriptObj.CdoClassIndex)?;
        return ResolvedZenImport::WithClass(Class, ObjectName, Outer);
    }

    // Fallback
    Ok(ResolvedZenImport::Native(OBJECT_CLASS_NAME, ObjectName, Outer))
}

fn ResolvePackageImport(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Ref: FPackageImportReference
) -> Result<ResolvedZenImport>
{
    let ImportedPackageIndex = Ref.ImportedPackageIndex() as usize;
    let &TargetPackageId = Header.ImportedPackages
        .get(ImportedPackageIndex)
        .with_context(|| format!("ImportedPackageIndex {} out of bounds", ImportedPackageIndex))?;

    let ImportedPublicExportHashIndex = Ref.ImportedPublicExportHashIndex() as usize;
    let &PublicExportHash = Header.ImportedPublicExportHashes
        .get(ImportedPublicExportHashIndex)
        .with_context(|| format!("ImportedPublicExportHashIndex {} out of bounds", ImportedPublicExportHashIndex))?;

    let TargetHeader = Ctx.Lookup(TargetPackageId)?;

    if !Header.ImportedPackageNames.is_empty()
    {
        let ExpectedName = Header.ImportedPackageNames
            .get(ImportedPackageIndex)
            .with_context(|| format!("ImportedPackageIndex {} out of bounds for ImportedPackageNames", ImportedPackageIndex))?;

        let ActualName = TargetHeader.PackageName();

        ensure!(
            ExpectedName == ActualName.as_ref(),
            "Imported package name mismatch in {}: expected {}, got {}",
            Header.PackageName(), ExpectedName, ActualName
        );
    }

    let Target = TargetHeader.ExportMap
        .iter()
        .find(|Export| Export.IsPublicExport() && Export.PublicExportHash == PublicExportHash)
        .with_context(|| format!("PublicExportHash 0x{:018X} not found in package {:?}", PublicExportHash, TargetHeader.PackageName()))?;

    ResolvePackageExport(Ctx, TargetHeader, Target)
}

fn ResolvePackageExport(
    Ctx: &FZenPackageContext,
    Header: &FZenPackageHeader,
    Export: &FExportMapEntry
) -> Result<ResolvedZenImport>
{
    let ExportName = Header.NameMap.Resolve(Export.ObjectName).into_owned();
    let ResolvedClass = ResolveZenObject(Ctx, Header, Export.ClassIndex, false)?;
    let ResolvedOuter = ResolveZenObject(Ctx, Header, Export.OuterIndex, true)?;
    ResolvedZenImport::WithClass(ResolvedClass, &ExportName, ResolvedOuter)
        .with_context(|| format!("Failed to resolve export '{}' in {}", ExportName, Header.PackageName()))
}
