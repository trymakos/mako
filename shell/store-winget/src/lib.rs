//! winget, asked over COM: what there is, what this PC has, and putting apps in and out.
//!
//! All of it waits for another process and for the internet: never on a thread that draws. A
//! [`Winget`] belongs to the thread that started it.
//!
//! `Microsoft.Management.Deployment.winmd` has to be beside the program: Windows reads from it how
//! to call the other process. Without it, starting answers [`Failure::Missing`].
#![cfg(windows)]

#[allow(warnings, clippy::all)]
#[rustfmt::skip]
mod bindings;
mod manifest;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use bindings::Microsoft::Management::Deployment::*;
use manifest::Wanted;
use store_core::{App, AppId, Details, Here, Local, Work, best_first, each_once, plain_notes, tidy_name, tidy_text};
use windows::System::ProcessorArchitecture;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{GUID, HRESULT, HSTRING, Interface};
use windows_future::{AsyncOperationProgressHandler, AsyncStatus, IAsyncOperationWithProgress};

const MANAGER: GUID = GUID::from_u128(0xC53A4F16_787E_42A4_B304_29EFFB4BF597);
const FIND: GUID = GUID::from_u128(0x572DED96_9C60_4526_8F92_EE7D91D38C1A);
const FILTER: GUID = GUID::from_u128(0xD02C9DAF_99DC_429C_B503_4E504E4AB000);
const COMPOSITE: GUID = GUID::from_u128(0x526534B8_7E46_47C8_8416_B1685C327D37);
const INSTALL: GUID = GUID::from_u128(0x1095F097_EB96_453B_B4E6_1613637F3B14);
const UNINSTALL: GUID = GUID::from_u128(0xE1D9A11E_9F85_4D87_9C17_2B93143ADB8D);

/// The proxy of the other process's interfaces is not there.
const NO_PROXY: HRESULT = HRESULT(0x8007_3D54_u32 as i32);
const NOT_REGISTERED: HRESULT = HRESULT(0x8004_0154_u32 as i32);

/// What a package's maker asks one to accept before it is put here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agreement {
    pub label: String,
    pub text: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no winget on this PC, or its description is not beside the program.
    Missing,
    Stopped,
    /// To be accepted first, by the user.
    Agreements(Vec<Agreement>),
    /// Nothing came.
    Unreachable,
    /// Windows forbids it on this PC.
    Forbidden,
    /// The app's own installer gave up; with its code.
    Installer(u32),
    NotFound,
    Other(String),
}

impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        match error.code() {
            NO_PROXY | NOT_REGISTERED => Self::Missing,
            code => Self::Other(format!("{:08X}", code.0)),
        }
    }
}

type Said<T> = Result<T, Failure>;

/// The file that puts an app in this PC, and where winget looks for it before it gets it itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parcel {
    pub url: String,
    /// Named after its sum, which winget checks before it runs the file.
    pub place: PathBuf,
}

/// Where an app of this PC is, as its installer told Windows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Its folder; empty if that was not told.
    pub folder: String,
    /// The command that takes it out, whose program is most often in that folder.
    pub remover: String,
}

fn new<T: Interface>(id: &GUID) -> windows::core::Result<T> {
    // SAFETY: A class of another process, by its registered name.
    unsafe { CoCreateInstance(id, None, CLSCTX_LOCAL_SERVER) }
}

struct Mta;

impl Mta {
    fn enter() -> Option<Self> {
        // SAFETY: Undone when it is dropped, on this same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok().then_some(Self)
    }
}

impl Drop for Mta {
    fn drop(&mut self) {
        // SAFETY: Undoes the one of `enter`.
        unsafe { CoUninitialize() };
    }
}

/// A list of the other process's, item by item: its iterator does not cross between the two.
macro_rules! each {
    ($list:expr) => {{
        let list = $list?;
        let mut all = Vec::with_capacity(list.Size()? as usize);
        for at in 0..list.Size()? {
            all.push(list.GetAt(at)?);
        }
        all
    }};
}

pub struct Winget {
    manager: PackageManager,
    /// What winget has to offer, once it was asked for.
    offered: Option<PackageCatalog>,
    _mta: Option<Mta>,
}

impl Winget {
    pub fn start() -> Said<Self> {
        let mta = Mta::enter();
        Ok(Self { manager: new(&MANAGER)?, offered: None, _mta: mta })
    }

    fn source(&self) -> Said<PackageCatalogReference> {
        // Its own source alone. The Store's in it has none of the Store's apps to show, and makes
        // looking through this PC take eight times longer.
        Ok(self.manager.GetPackageCatalogByName(&HSTRING::from("winget"))?)
    }

    fn connected(&self, reference: &PackageCatalogReference) -> Said<PackageCatalog> {
        let connected = reference.Connect()?;
        match connected.Status()? {
            ConnectResultStatus::Ok => Ok(connected.PackageCatalog()?),
            _ => Err(Failure::Unreachable),
        }
    }

    fn offered(&mut self) -> Said<PackageCatalog> {
        if let Some(offered) = &self.offered {
            return Ok(offered.clone());
        }
        let offered = self.connected(&self.source()?)?;
        self.offered = Some(offered.clone());
        Ok(offered)
    }

    /// This PC's apps, each with what winget offers of it.
    fn here(&self) -> Said<PackageCatalog> {
        let options: CreateCompositePackageCatalogOptions = new(&COMPOSITE)?;
        options.Catalogs()?.Append(&self.source()?)?;
        options.SetCompositeSearchBehavior(CompositeSearchBehavior::LocalCatalogs)?;
        self.connected(&self.manager.CreateCompositePackageCatalog(&options)?)
    }

    fn find(
        catalog: &PackageCatalog,
        field: PackageMatchField,
        how: PackageFieldMatchOption,
        words: &str,
        most: u32,
    ) -> Said<Vec<CatalogPackage>> {
        let options: FindPackagesOptions = new(&FIND)?;
        if !words.is_empty() {
            let filter: PackageMatchFilter = new(&FILTER)?;
            filter.SetField(field)?;
            filter.SetOption(how)?;
            filter.SetValue(&HSTRING::from(words))?;
            options.Selectors()?.Append(&filter)?;
        }
        options.SetResultLimit(most)?;
        let found = catalog.FindPackages(&options)?;
        if found.Status()? != FindPackagesResultStatus::Ok {
            return Err(Failure::Unreachable);
        }
        let mut packages = Vec::new();
        for one in each!(found.Matches()) {
            packages.push(one.CatalogPackage()?);
        }
        Ok(packages)
    }

    fn by_id(catalog: &PackageCatalog, id: &str) -> Said<CatalogPackage> {
        let how = PackageFieldMatchOption::EqualsCaseInsensitive;
        Self::find(catalog, PackageMatchField::Id, how, id, 1)?.pop().ok_or(Failure::NotFound)
    }

    /// The apps that answer `words`, best first.
    pub fn search(&mut self, words: &str, most: u32) -> Said<Vec<App>> {
        let catalog = self.offered()?;
        let how = PackageFieldMatchOption::ContainsCaseInsensitive;
        // The same app can come a hundred times before the next one. Finding them is quick, and so are
        // their ids and names; all else of an app is a file that winget gets from the internet.
        let packages = Self::find(&catalog, PackageMatchField::CatalogDefault, how, words, most * 15)?;
        let text = |said: windows::core::Result<HSTRING>| said.unwrap_or_default().to_string();
        let told = packages.iter().map(|package| (text(package.Id()), text(package.Name())));
        let mut apps: Vec<App> = each_once(told, Clone::clone)
            .into_iter()
            .map(|(id, name)| App { maker: maker_in(&id), ..App::named(AppId::winget(&id), tidy_name(&name)) })
            .collect();
        best_first(&mut apps, words);
        apps.truncate(most as usize);
        Ok(apps)
    }

    /// An app and what its page has, in the words of `locale` (`pt-BR`) if its maker wrote them.
    pub fn page(&mut self, id: &str, locale: &str) -> Said<(App, Details)> {
        let package = Self::by_id(&self.offered()?, id)?;
        let version = package.DefaultInstallVersion()?;
        let mut app = offered_app(&package)?;
        let told = version
            .GetCatalogPackageMetadata2(&HSTRING::from(locale))
            .or_else(|_| version.GetCatalogPackageMetadata())?;
        let text = |said: windows::core::Result<HSTRING>| said.map(|text| text.to_string()).unwrap_or_default();
        let short = tidy_text(&text(told.ShortDescription()));
        let long = tidy_text(&text(told.Description()));
        let site = [text(told.PackageUrl()), text(told.PublisherUrl())].into_iter().find(|url| is_web(url));
        app.maker = Some(text(told.Publisher())).filter(|maker| !maker.is_empty()).unwrap_or(app.maker);
        app.logo = logo(&told);
        let details = Details {
            text: if long.len() > short.len() { long } else { short },
            notes: plain_notes(&text(told.ReleaseNotes())),
            version: text(version.Version()),
            site: site.unwrap_or_default(),
            support: Some(text(told.PublisherSupportUrl())).filter(|url| is_web(url)).unwrap_or_default(),
            licence: text(told.License()),
            ..Details::default()
        };
        Ok((app, details))
    }

    /// All that this PC has.
    pub fn installed(&mut self) -> Said<Vec<Local>> {
        let packages = Self::find(&self.here()?, PackageMatchField::Name, PackageFieldMatchOption::Equals, "", 0)?;
        Ok(packages.iter().filter_map(|package| installed_app(package).ok()).collect())
    }

    /// The app that this PC has by winget's name `id`, if it does.
    pub fn installed_one(&mut self, id: &str) -> Said<Option<Local>> {
        match Self::by_id(&self.here()?, id) {
            Ok(package) => Ok(Some(installed_app(&package)?)),
            Err(Failure::NotFound) => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// Where the app is that this PC has by winget's name `id`.
    pub fn place(&mut self, id: &str) -> Said<Place> {
        // Without its package, the version answers nothing.
        let package = Self::by_id(&self.here()?, id)?;
        let version = package.InstalledVersion()?;
        Ok(Place {
            folder: version.GetMetadata(PackageVersionMetadataField::InstalledLocation)?.to_string(),
            remover: version.GetMetadata(PackageVersionMetadataField::StandardUninstallCommand)?.to_string(),
        })
    }

    /// The file that [`install`](Self::install) is going to need, for it to be there already.
    ///
    /// winget has Windows' own service get it, which on some PCs brings nothing for a whole minute
    /// before winget gives it up and gets the file in the plain way. A file that is in its place is
    /// used as it is, once its sum was checked. `None`: winget has to get this one by itself.
    pub fn parcel(&mut self, id: &str, update: bool, accepted: bool) -> Said<Option<Parcel>> {
        let package = Self::by_id(&if update { self.here()? } else { self.offered()? }, id)?;
        if !accepted && !agreements(&package).unwrap_or_default().is_empty() {
            return Ok(None);
        }
        let version = package.DefaultInstallVersion()?;
        let options: InstallOptions = new(&INSTALL)?;
        options.SetPackageInstallScope(PackageInstallScope::Any)?;
        // An older winget cannot say which one it would take.
        let Ok(chosen) = version.GetApplicableInstaller(&options) else { return Ok(None) };
        let mut wanted = Wanted {
            machine: machine_name(chosen.Architecture()?).to_string(),
            kinds: vec![kind_name(chosen.InstallerType()?).to_string()],
            scope: scope_name(chosen.Scope()?).to_string(),
            locale: chosen.Locale().map(|locale| locale.to_string()).unwrap_or_default(),
        };
        // What is here is made newer by an installer of the same kind.
        if let (true, Ok(old)) = (update, package.InstalledVersion()) {
            let told = |field| old.GetMetadata(field).map(|text| text.to_string()).unwrap_or_default();
            let old = told(PackageVersionMetadataField::InstallerType);
            wanted.kinds = wanted.kinds.iter().flat_map(|new| manifest::kinds_over(&old, new)).collect();
            let scope = told(PackageVersionMetadataField::InstalledScope);
            if ["user", "machine"].iter().any(|one| scope.eq_ignore_ascii_case(one)) {
                wanted.scope = scope;
            }
        }
        let (id, version) = (package.Id()?.to_string(), version.Version()?.to_string());
        if !manifest::is_plain(&id) || !manifest::is_plain(&version) {
            return Ok(None);
        }
        let folder = std::env::temp_dir().join("WinGet");
        let found = description(&folder, &id, &version).and_then(|text| manifest::the_one(&text, &wanted));
        Ok(found.map(|(url, sum)| Parcel { url, place: folder.join(format!("{id}.{version}")).join(sum) }))
    }

    /// Puts an app here, or its newer version over the one that is. `progress` hears of it from
    /// another thread; `stop` ends it. An app whose maker wants something accepted is not touched
    /// before `accepted`.
    pub fn install(
        &mut self,
        id: &str,
        accepted: bool,
        stop: &AtomicBool,
        progress: impl Fn(Work) + Send + Sync + 'static,
    ) -> Said<()> {
        let here = Self::by_id(&self.here()?, id);
        let update = here.as_ref().is_ok_and(|package| package.IsUpdateAvailable().unwrap_or(false));
        let package = match here {
            Ok(package) if update => package,
            _ => Self::by_id(&self.offered()?, id)?,
        };
        if !accepted {
            let wanted = agreements(&package).unwrap_or_default();
            if !wanted.is_empty() {
                return Err(Failure::Agreements(wanted));
            }
        }
        let options: InstallOptions = new(&INSTALL)?;
        options.SetAcceptPackageAgreements(accepted)?;
        // Its window, if it has one, shows how it goes and asks nothing.
        options.SetPackageInstallMode(PackageInstallMode::Silent)?;
        options.SetPackageInstallScope(PackageInstallScope::Any)?;
        let going = if update {
            self.manager.UpgradePackageAsync(&package, &options)?
        } else {
            self.manager.InstallPackageAsync(&package, &options)?
        };
        let heard = Arc::new(AtomicU32::new(u32::MAX));
        let told = heard.clone();
        // Heard by the other process's threads. If it cannot call here, there is no ring that
        // fills, and all the rest is the same.
        let _ = going.SetProgress(&AsyncOperationProgressHandler::new(move |_, now: windows_core::Ref<'_, InstallProgress>| {
            let now = &*now;
            let work = match now.State {
                PackageInstallProgressState::Queued => Work::Waiting,
                PackageInstallProgressState::Downloading => Work::Coming(now.DownloadProgress.clamp(0.0, 1.0) as f32),
                _ => Work::Placing,
            };
            // It says the same many times over.
            let mark = match work {
                Work::Waiting | Work::Leaving => 0,
                Work::Coming(part) => 1 + (part * 200.0) as u32,
                Work::Placing => 1000,
            };
            if told.swap(mark, Ordering::Relaxed) != mark {
                progress(work);
            }
            Ok(())
        }));
        let done = ended(&going, stop)?;
        match done.Status()? {
            InstallResultStatus::Ok => Ok(()),
            InstallResultStatus::BlockedByPolicy => Err(Failure::Forbidden),
            InstallResultStatus::DownloadError | InstallResultStatus::CatalogError => Err(Failure::Unreachable),
            InstallResultStatus::InstallError => Err(Failure::Installer(done.InstallerErrorCode().unwrap_or_default())),
            InstallResultStatus::PackageAgreementsNotAccepted => {
                Err(Failure::Agreements(agreements(&package).unwrap_or_default()))
            }
            // Its newest is here already.
            InstallResultStatus::NoApplicableUpgrade => Ok(()),
            _ => Err(Failure::Other(format!("{:08X}", done.ExtendedErrorCode().unwrap_or_default().0))),
        }
    }

    /// Takes an app out of this PC, with its own remover.
    pub fn remove(&mut self, id: &str, stop: &AtomicBool) -> Said<()> {
        let package = Self::by_id(&self.here()?, id)?;
        let options: UninstallOptions = new(&UNINSTALL)?;
        options.SetPackageUninstallMode(PackageUninstallMode::Silent)?;
        let done = ended(&self.manager.UninstallPackageAsync(&package, &options)?, stop)?;
        match done.Status()? {
            UninstallResultStatus::Ok => Ok(()),
            UninstallResultStatus::BlockedByPolicy => Err(Failure::Forbidden),
            UninstallResultStatus::UninstallError => {
                Err(Failure::Installer(done.UninstallerErrorCode().unwrap_or_default()))
            }
            _ => Err(Failure::Other(format!("{:08X}", done.ExtendedErrorCode().unwrap_or_default().0))),
        }
    }
}

/// Waits for something of the other process's to end, or ends it.
fn ended<T, P>(going: &IAsyncOperationWithProgress<T, P>, stop: &AtomicBool) -> Said<T>
where
    T: windows::core::RuntimeType + 'static,
    P: windows::core::RuntimeType + 'static,
{
    let mut asked = false;
    loop {
        match going.Status()? {
            AsyncStatus::Started => {
                if stop.load(Ordering::Relaxed) && !asked {
                    asked = true;
                    let _ = going.Cancel();
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            AsyncStatus::Canceled => return Err(Failure::Stopped),
            _ => return going.GetResults().map_err(|why| if asked { Failure::Stopped } else { why.into() }),
        }
    }
}

/// What winget has on the disk about a version of an app: it has just read it.
fn description(folder: &Path, id: &str, version: &str) -> Option<String> {
    let apps = folder.join("cache").join("V2_M").join("Microsoft.Winget.Source_8wekyb3d8bbwe").join("manifests");
    let first = id.chars().next()?.to_ascii_lowercase().to_string();
    let of_app = id.split('.').fold(apps.join(first), |folder, part| folder.join(part)).join(version);
    let files = std::fs::read_dir(of_app).ok()?.flatten().filter(|file| file.file_type().is_ok_and(|kind| kind.is_file()));
    let newest = files.max_by_key(|file| file.metadata().and_then(|told| told.modified()).ok())?;
    std::fs::read_to_string(newest.path()).ok()
}

fn machine_name(machine: ProcessorArchitecture) -> &'static str {
    match machine {
        ProcessorArchitecture::X64 => "x64",
        ProcessorArchitecture::X86 | ProcessorArchitecture::X86OnArm64 => "x86",
        ProcessorArchitecture::Arm64 => "arm64",
        ProcessorArchitecture::Arm => "arm",
        ProcessorArchitecture::Neutral => "neutral",
        _ => "",
    }
}

fn kind_name(kind: PackageInstallerType) -> &'static str {
    match kind {
        PackageInstallerType::Inno => "inno",
        PackageInstallerType::Wix => "wix",
        PackageInstallerType::Msi => "msi",
        PackageInstallerType::Nullsoft => "nullsoft",
        PackageInstallerType::Zip => "zip",
        PackageInstallerType::Msix => "msix",
        PackageInstallerType::Exe => "exe",
        PackageInstallerType::Burn => "burn",
        PackageInstallerType::Portable => "portable",
        PackageInstallerType::Font => "font",
        _ => "",
    }
}

fn scope_name(scope: PackageInstallerScope) -> &'static str {
    match scope {
        PackageInstallerScope::User => "user",
        PackageInstallerScope::System => "machine",
        _ => "",
    }
}

/// What gets an app when it is typed in a terminal.
pub fn typed(id: &str) -> String {
    format!("winget install --id {id} --exact")
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Whose an app is, as winget's name for it begins: "Maker.App".
fn maker_in(id: &str) -> String {
    id.split('.').next().unwrap_or_default().to_string()
}

fn offered_app(package: &CatalogPackage) -> windows::core::Result<App> {
    let mut app = App::named(AppId::winget(&package.Id()?.to_string()), tidy_name(&package.Name()?.to_string()));
    let publisher = package.DefaultInstallVersion().and_then(|version| version.Publisher());
    let publisher = publisher.map(|name| name.to_string()).unwrap_or_default();
    app.maker = if publisher.is_empty() { maker_in(&app.id.id) } else { publisher };
    Ok(app)
}

fn installed_app(package: &CatalogPackage) -> windows::core::Result<Local> {
    let version = package.InstalledVersion()?;
    let offered = package.DefaultInstallVersion();
    let mut app = App::named(AppId::winget(&package.Id()?.to_string()), tidy_name(&package.Name()?.to_string()));
    app.maker = version.Publisher().map(|name| name.to_string()).unwrap_or_default();
    if let Ok(families) = version.PackageFamilyNames() {
        for at in 0..families.Size()? {
            app.families.push(families.GetAt(at)?.to_string());
        }
    }
    let newer = match &offered {
        Ok(offered) if package.IsUpdateAvailable()? => Some(offered.Version()?.to_string()),
        _ => None,
    };
    Ok(Local { app, here: Here { version: version.Version()?.to_string(), newer }, known: offered.is_ok() })
}

fn logo(told: &CatalogPackageMetadata) -> Option<String> {
    let icons = told.Icons().ok()?;
    let urls = (0..icons.Size().ok()?).filter_map(|at| Some(icons.GetAt(at).ok()?.Url().ok()?.to_string()));
    let urls: Vec<String> = urls.filter(|url| url.starts_with("https://")).collect();
    urls.into_iter().next_back()
}

fn agreements(package: &CatalogPackage) -> windows::core::Result<Vec<Agreement>> {
    let list = package.DefaultInstallVersion()?.GetCatalogPackageMetadata()?.Agreements()?;
    let mut all = Vec::new();
    for at in 0..list.Size()? {
        let one = list.GetAt(at)?;
        all.push(Agreement {
            label: one.Label()?.to_string(),
            text: one.Text()?.to_string(),
            url: one.Url()?.to_string(),
        });
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_of_windows_has_its_code() {
        let error = |code: u32| Failure::from(windows::core::Error::from_hresult(HRESULT(code as i32)));
        assert_eq!(error(0x8004_0154), Failure::Missing);
        assert_eq!(error(0x8007_0005), Failure::Other("80070005".into()));
    }

    /// Asks this PC's winget, over the internet; installs nothing.
    #[test]
    #[ignore = "asks winget itself"]
    fn winget_answers() {
        let mut winget = Winget::start().expect("winget");
        let ids = std::env::var("MAKO_STORE_WINGET_IDS").unwrap_or_default();
        for id in ids.split(',').filter(|id| !id.is_empty()) {
            match winget.page(id, "pt-BR") {
                Ok((app, details)) => println!("{id}: {} | {} | {} | {}", app.name, app.maker, details.version, details.text.len()),
                Err(why) => println!("{id}: {why:?}"),
            }
        }
        for id in ids.split(',').filter(|id| !id.is_empty()) {
            println!("{id} is at {:?}", winget.place(id));
            for update in [false, true] {
                let began = std::time::Instant::now();
                let parcel = winget.parcel(id, update, false);
                let url = parcel.map(|parcel| parcel.map(|parcel| parcel.url));
                println!("{id}, update {update}: {url:?} in {:?}", began.elapsed());
            }
        }
        let found = winget.installed().expect("this PC's apps");
        println!("{} here, {} known, {} to update", found.len(), found.iter().filter(|one| one.known).count(),
            found.iter().filter(|one| one.here.newer.is_some()).count());
        assert!(!winget.search("krita", 5).expect("a search").is_empty());
    }
}
