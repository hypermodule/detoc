use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use clap::Args;
use clap::builder::{PossibleValuesParser, TypedValueParser, ValueParser};
use detoc::common::EEngineVersion;
use detoc::pipeline::{EOperationStage, IProgressObserver};
use indicatif::{ProgressBar, ProgressStyle};

#[derive(Args, Debug)]
pub struct FVersionArg
{
    /// Unreal Engine version
    #[arg(
        long = "version",
        ignore_case = true,
        required = true,
        value_parser = EngineVersionParser()
    )]
    pub Version: EEngineVersion,
}

pub fn EngineVersionParser() -> ValueParser
{
    let Versions: Vec<&'static str> = EEngineVersion::ALL.iter().map(|Version| Version.ToString()).collect();
    ValueParser::from(PossibleValuesParser::new(Versions).try_map(|Val| EEngineVersion::FromString(&Val)))
}

/*
================
Progress bar
================
*/

pub fn MakeSpinner(Message: &str) -> ProgressBar
{
    let Spinner = ProgressBar::new_spinner();
    Spinner.set_style(ProgressStyle::with_template("{spinner:.cyan} {msg}").unwrap());
    Spinner.set_message(Message.to_string());
    Spinner.enable_steady_tick(Duration::from_millis(80));
    Spinner
}

pub fn MakeProgressBar(Total: usize) -> ProgressBar
{
    const Template: &str = "{spinner:.green} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} ({eta})";

    let Bar = ProgressBar::new(Total as u64);
    Bar.set_style(ProgressStyle::with_template(Template).unwrap().progress_chars("#-"));
    Bar
}

pub struct FCliProgressObserver
{
    Current: Mutex<Option<ProgressBar>>,
}

impl FCliProgressObserver
{

pub fn New() -> Self
{
    Self { Current: Mutex::new(None) }
}

pub fn Finish(&self)
{
    if let Some(Bar) = self.Current.lock().unwrap().take()
    {
        Bar.finish_and_clear();
    }
}

fn SetBar(&self, NewBar: ProgressBar)
{
    let mut Guard = self.Current.lock().unwrap();
    if let Some(OldBar) = Guard.replace(NewBar)
    {
        OldBar.finish_and_clear();
    }
}

} // impl FCliProgressObserver

impl Drop for FCliProgressObserver
{

fn drop(&mut self)
{
    self.Finish();
}

} // impl Drop for FCliProgressObserver

impl IProgressObserver for FCliProgressObserver
{

fn OnStage(&self, Stage: EOperationStage)
{
    match Stage
    {
        EOperationStage::ReadingPackageHeaders => self.SetBar(MakeSpinner("Reading package headers...")),
        EOperationStage::Packing { Total } | EOperationStage::Unpacking { Total } => self.SetBar(MakeProgressBar(Total)),
        EOperationStage::FinalizingContainer => self.SetBar(MakeSpinner("Finalizing container...")),
    }
}

fn OnItemCompleted(&self)
{
    if let Some(Bar) = self.Current.lock().unwrap().as_ref()
    {
        Bar.inc(1);
    }
}

fn OnItemError(&self, RelPath: &Path, Error: &anyhow::Error)
{
    let Message = format!("ERROR {}: {:#}", RelPath.display(), Error);
    let Guard = self.Current.lock().unwrap();
    if let Some(Bar) = Guard.as_ref()
    {
        Bar.println(Message);
    }
    else
    {
        eprintln!("{}", Message);
    }
}

} // impl IProgressObserver for FCliProgressObserver
