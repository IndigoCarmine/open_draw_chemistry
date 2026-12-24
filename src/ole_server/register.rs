//! Registering the OLE server for the current user (`--register-ole` / `--unregister-ole`).
//!
//! Everything goes under `HKCU\Software\Classes`, so no administrator rights are needed:
//!
//! - `CLSID\{ours}`: the server (`LocalServer32`), the default handler (`InprocHandler32`),
//!   ProgIDs, `Insertable`, `DefaultIcon`, `MiscStatus`, the verbs and the short user types;
//! - the ProgIDs `OpenDrawChemistry.Document.1` and `OpenDrawChemistry.Document`;
//! - the same for the 3D model class (`CLSID\{3D}`, `OpenDrawChemistry.Model3D.1` and
//!   `OpenDrawChemistry.Model3D`): the 3D view embedded in Office, served by the same command;
//! - only when ChemDraw is **not** installed: `CLSID\{ChemDraw}\TreatAs = {ours}`, so the
//!   ChemDraw objects in Office documents open here. Where ChemDraw is installed nothing of
//!   ChemDraw's is written (a per-user `TreatAs` would override ChemDraw's own registration).
//!
//! What was created is recorded in our class key (value [`RECORD_VALUE`]) and unregistering
//! removes exactly that. The registry location is a [`Hive`], so the tests run against a
//! scratch key and never touch the real classes.
//!
//! A registration can outlive the executable it names. The installer registers as the user who
//! started it (`runasoriginaluser`), but its uninstaller runs `--unregister-ole` as whoever it
//! runs as: Inno Setup has no `runasoriginaluser` for `[UninstallRun]`, and `ExecAsOriginalUser`
//! is not supported at uninstall time. When the install was elevated with another administrator
//! account, that is the administrator, and the original user's classes would keep a server (and
//! ChemDraw's `TreatAs`) pointing at a deleted executable. Two things undo that:
//!
//! - `--unregister-ole` also removes this app's registration from every other user whose
//!   classes are loaded (`HKEY_USERS\<SID>_Classes`) when it serves from this very executable
//!   ([`unregister_other_users`]): the user who started the uninstall is logged on, so theirs
//!   is loaded. Writing there needs the administrator rights an elevated uninstall has; without
//!   them each such user is skipped.
//! - Each normal start removes the current user's registration when its executable is gone from
//!   a drive that is still there ([`unregister_if_stale`]), for a user who was not logged on at
//!   the uninstall, or a portable copy that was moved or deleted.
//!
//! Registering machine-wide (`HKLM\Software\Classes`, through the installer's `[Registry]`,
//! which its uninstaller removes) would avoid the problem, but it is not done: it needs
//! administrator rights the per-user install does not have, and ChemDraw's `TreatAs` would have
//! to be written into ChemDraw's own machine-wide class, which a later ChemDraw install writes
//! too and which an uninstall must never delete.
//!
//! Not verified here, as it needs two accounts and a real install: that an elevated uninstaller
//! can open another user's loaded `_Classes` hive for writing (by default administrators have
//! full control of it), and that the hive of the user who started the uninstall is loaded under
//! `HKEY_USERS` while the uninstaller runs.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_USERS, KEY_READ, KEY_WOW64_32KEY,
    KEY_WOW64_64KEY, KEY_WRITE, REG_CREATE_KEY_DISPOSITION, REG_CREATED_NEW_KEY, REG_MULTI_SZ,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyW, RegDeleteTreeW, RegEnumKeyExW, RegOpenKeyExW, RegQueryInfoKeyW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::{
    CHEMDRAW_CLSID, CHEMDRAW_PROG_IDS, CLSID, CLSID_3D, Kind, PROG_ID, PROG_ID_3D,
    PROG_ID_3D_CURRENT, PROG_ID_CURRENT, guid_string,
};

/// The value in our class key listing the keys registration created.
pub const RECORD_VALUE: &str = "OpenDrawChemistry.Registered";

/// Where classes are read from and written to.
#[derive(Debug, Clone)]
pub struct Hive {
    /// Read for what is installed (the merged `HKEY_CLASSES_ROOT` in real use).
    read_root: HKEY,
    read_path: String,
    /// Written to (`HKCU\Software\Classes` in real use).
    write_root: HKEY,
    write_path: String,
}

impl Hive {
    /// The current user's classes, checked against everything registered on the PC.
    pub fn current_user() -> Self {
        Self {
            read_root: HKEY_CLASSES_ROOT,
            read_path: String::new(),
            write_root: HKEY_CURRENT_USER,
            write_path: r"Software\Classes".to_owned(),
        }
    }

    /// The classes of a user whose profile is loaded: `HKEY_USERS\<key>`, where `key` is
    /// `<SID>_Classes`. Only written to (unregistering never reads the merged view).
    fn loaded_user(key: &str) -> Self {
        Self {
            read_root: HKEY_USERS,
            read_path: key.to_owned(),
            write_root: HKEY_USERS,
            write_path: key.to_owned(),
        }
    }

    /// A stand-in for the classes at `HKCU\<path>`, both read and written (tests).
    pub fn scratch(path: &str) -> Self {
        Self {
            read_root: HKEY_CURRENT_USER,
            read_path: path.to_owned(),
            write_root: HKEY_CURRENT_USER,
            write_path: path.to_owned(),
        }
    }

    fn read(&self, sub: &str) -> String {
        join(&self.read_path, sub)
    }

    fn write(&self, sub: &str) -> String {
        join(&self.write_path, sub)
    }
}

fn join(base: &str, sub: &str) -> String {
    match (base.is_empty(), sub.is_empty()) {
        (true, _) => sub.to_owned(),
        (_, true) => base.to_owned(),
        _ => format!(r"{base}\{sub}"),
    }
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from RegOpenKeyExW/RegCreateKeyExW and is closed once.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn check(e: WIN32_ERROR) -> windows::core::Result<()> {
    if e == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(windows::core::Error::from_hresult(e.to_hresult()))
    }
}

fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
    let mut key = HKEY::default();
    // SAFETY: valid root, a NUL-terminated path, and an out-pointer to a local.
    let e = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, access, &mut key) };
    (e == ERROR_SUCCESS).then_some(Key(key))
}

/// Create (or open) `path`; whether it was newly created.
fn create(root: HKEY, path: &str) -> windows::core::Result<(Key, bool)> {
    let mut key = HKEY::default();
    let mut disposition = REG_CREATE_KEY_DISPOSITION::default();
    // SAFETY: as in `open`; the disposition out-pointer is a local.
    check(unsafe {
        RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut key,
            Some(&mut disposition),
        )
    })?;
    Ok((Key(key), disposition == REG_CREATED_NEW_KEY))
}

fn set(key: &Key, name: &str, kind: REG_VALUE_TYPE, data: &[u16]) -> windows::core::Result<()> {
    // SAFETY: `data` is a valid buffer of the given length in bytes.
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
    check(unsafe { RegSetValueExW(key.0, &HSTRING::from(name), None, kind, Some(bytes)) })
}

fn set_str(key: &Key, name: &str, value: &str) -> windows::core::Result<()> {
    let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    set(key, name, REG_SZ, &data)
}

fn set_multi(key: &Key, name: &str, values: &[String]) -> windows::core::Result<()> {
    let mut data: Vec<u16> = Vec::new();
    for v in values {
        data.extend(v.encode_utf16());
        data.push(0);
    }
    data.push(0);
    set(key, name, REG_MULTI_SZ, &data)
}

/// The string value `name` of the key at `path`, when both exist.
pub(crate) fn read_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    get(&open(root, path, KEY_READ)?, name)
}

/// A string (or multi-string, NUL-separated) value.
fn get(key: &Key, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut size = 0u32;
    // SAFETY: size query with no buffer, then a read into a buffer of that size.
    unsafe {
        if RegQueryValueExW(key.0, &name, None, None, None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        if RegQueryValueExW(
            key.0,
            &name,
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        ) != ERROR_SUCCESS
        {
            return None;
        }
        buf.truncate(size as usize / 2);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        Some(String::from_utf16_lossy(&buf))
    }
}

fn delete_tree(root: HKEY, path: &str) -> windows::core::Result<()> {
    let path = HSTRING::from(path);
    // SAFETY: valid root and path. RegDeleteTreeW empties the key; RegDeleteKeyW removes it.
    unsafe {
        let e = RegDeleteTreeW(root, &path);
        if e != ERROR_FILE_NOT_FOUND {
            check(e)?;
        }
        let e = RegDeleteKeyW(root, &path);
        if e != ERROR_FILE_NOT_FOUND {
            check(e)?;
        }
    }
    Ok(())
}

fn is_empty(root: HKEY, path: &str) -> bool {
    let Some(key) = open(root, path, KEY_READ) else {
        return false;
    };
    let (mut subkeys, mut values) = (0u32, 0u32);
    // SAFETY: counts into locals.
    let e = unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut subkeys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    };
    e == ERROR_SUCCESS && subkeys == 0 && values == 0
}

/// Whether ChemDraw is installed: its class has a local server (in either registry view), or
/// one of its ProgIDs is registered. Only keys ChemDraw writes are looked at, never the
/// `TreatAs` this app may have added.
pub fn chemdraw_installed(hive: &Hive) -> bool {
    let class = format!(r"CLSID\{}", guid_string(CHEMDRAW_CLSID));
    let server = [r"LocalServer32", r"LocalServer"].iter().any(|s| {
        [KEY_WOW64_64KEY, KEY_WOW64_32KEY].iter().any(|&view| {
            open(
                hive.read_root,
                &hive.read(&format!(r"{class}\{s}")),
                KEY_READ | view,
            )
            .is_some()
        })
    });
    server
        || CHEMDRAW_PROG_IDS.iter().any(|id| {
            open(
                hive.read_root,
                &hive.read(&format!(r"{id}\CLSID")),
                KEY_READ,
            )
            .is_some()
        })
}

/// What [`register`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// ChemDraw's class now opens in this app.
    pub treat_as: bool,
    /// A `TreatAs` from an earlier registration was removed because ChemDraw is now installed.
    pub removed_stale_treat_as: bool,
    /// The keys created, relative to the classes root.
    pub created: Vec<String>,
}

fn our_class() -> String {
    format!(r"CLSID\{}", guid_string(CLSID))
}

fn class_3d() -> String {
    format!(r"CLSID\{}", guid_string(CLSID_3D))
}

/// One of this app's classes as registered: its class id, ProgIDs and kind.
struct Class {
    kind: Kind,
    clsid: u128,
    prog_id: &'static str,
    prog_id_current: &'static str,
}

const CLASSES: [Class; 2] = [
    Class {
        kind: Kind::Structure,
        clsid: CLSID,
        prog_id: PROG_ID,
        prog_id_current: PROG_ID_CURRENT,
    },
    Class {
        kind: Kind::Model3d,
        clsid: CLSID_3D,
        prog_id: PROG_ID_3D,
        prog_id_current: PROG_ID_3D_CURRENT,
    },
];

fn chemdraw_class() -> String {
    format!(r"CLSID\{}", guid_string(CHEMDRAW_CLSID))
}

/// Register the server at `exe` (its `LocalServer32` command: the quoted path, then `args`).
pub fn register(hive: &Hive, exe: &Path, args: &str) -> windows::core::Result<Registered> {
    let ours = guid_string(CLSID);
    let class = our_class();
    let exe_s = exe.display().to_string();
    let mut created: Vec<String> = read_record(hive);
    let mut note = |path: &str, new: bool| {
        if new && !created.iter().any(|c| c == path) {
            created.push(path.to_owned());
        }
    };

    let command = if args.is_empty() {
        format!("\"{exe_s}\"")
    } else {
        format!("\"{exe_s}\" {args}")
    };
    for c in &CLASSES {
        let id = guid_string(c.clsid);
        let class = format!(r"CLSID\{id}");
        let (key, new) = create(hive.write_root, &hive.write(&class))?;
        note(&class, new);
        set_str(&key, "", c.kind.user_type())?;
        let sub = |name: &str, value: &str| -> windows::core::Result<()> {
            let (k, _) = create(hive.write_root, &hive.write(&format!(r"{class}\{name}")))?;
            set_str(&k, "", value)
        };
        sub("LocalServer32", &command)?;
        sub("InprocHandler32", "ole32.dll")?;
        sub("ProgID", c.prog_id)?;
        sub("VersionIndependentProgID", c.prog_id_current)?;
        sub("Insertable", "")?;
        sub("DefaultIcon", &format!("{exe_s},0"))?;
        // OLEMISC_CANTLINKINSIDE: no links into the drawing.
        sub("MiscStatus", "16")?;
        // MF_STRING (0), OLEVERBATTRIB_ONCONTAINERMENU (2).
        sub(r"Verb\0", &format!("{},0,2", t!("ole.server.verb_edit")))?;
        sub(r"Verb\1", &format!("{},0,2", t!("ole.server.verb_open")))?;
        sub(r"AuxUserType\2", c.kind.user_type_short())?;
        sub(r"AuxUserType\3", crate::APP_NAME)?;

        for (prog_id, versioned) in [(c.prog_id, true), (c.prog_id_current, false)] {
            let (k, new) = create(hive.write_root, &hive.write(prog_id))?;
            note(prog_id, new);
            set_str(&k, "", c.kind.user_type())?;
            let (k, _) = create(hive.write_root, &hive.write(&format!(r"{prog_id}\CLSID")))?;
            set_str(&k, "", &id)?;
            if versioned {
                create(
                    hive.write_root,
                    &hive.write(&format!(r"{prog_id}\Insertable")),
                )?;
            } else {
                let (v, _) = create(hive.write_root, &hive.write(&format!(r"{prog_id}\CurVer")))?;
                set_str(&v, "", c.prog_id)?;
            }
        }
    }

    let treat_as_path = format!(r"{}\TreatAs", chemdraw_class());
    let mut removed_stale_treat_as = false;
    let treat_as = if chemdraw_installed(hive) {
        // Undo a TreatAs written before ChemDraw was installed, so ChemDraw gets its objects.
        if treat_as_is_ours(hive) {
            remove_treat_as(hive)?;
            created.retain(|c| *c != treat_as_path && *c != chemdraw_class());
            removed_stale_treat_as = true;
        }
        false
    } else {
        let cd_class = chemdraw_class();
        let (_, new) = create(hive.write_root, &hive.write(&cd_class))?;
        note(&cd_class, new);
        let (k, new) = create(hive.write_root, &hive.write(&treat_as_path))?;
        note(&treat_as_path, new);
        set_str(&k, "", &ours)?;
        true
    };

    let (key, _) = create(hive.write_root, &hive.write(&class))?;
    set_multi(&key, RECORD_VALUE, &created)?;
    Ok(Registered {
        treat_as,
        removed_stale_treat_as,
        created,
    })
}

fn read_record(hive: &Hive) -> Vec<String> {
    open(hive.write_root, &hive.write(&our_class()), KEY_READ)
        .and_then(|k| get(&k, RECORD_VALUE))
        .map(|s| {
            s.split('\0')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn treat_as_is_ours(hive: &Hive) -> bool {
    open(
        hive.write_root,
        &hive.write(&format!(r"{}\TreatAs", chemdraw_class())),
        KEY_READ,
    )
    .and_then(|k| get(&k, ""))
    .is_some_and(|v| v.eq_ignore_ascii_case(&guid_string(CLSID)))
}

/// Remove our `TreatAs` from ChemDraw's class, and the class key when we left it empty.
fn remove_treat_as(hive: &Hive) -> windows::core::Result<()> {
    if treat_as_is_ours(hive) {
        delete_tree(
            hive.write_root,
            &hive.write(&format!(r"{}\TreatAs", chemdraw_class())),
        )?;
    }
    let class = hive.write(&chemdraw_class());
    if is_empty(hive.write_root, &class) {
        delete_tree(hive.write_root, &class)?;
    }
    Ok(())
}

/// Remove what [`register`] created. Our own class and ProgIDs are removed even without a
/// record (they are only ever ours); ChemDraw's class only loses a `TreatAs` pointing here.
pub fn unregister(hive: &Hive) -> windows::core::Result<()> {
    let record = read_record(hive);
    let treat_as_path = format!(r"{}\TreatAs", chemdraw_class());
    if record.contains(&treat_as_path) || treat_as_is_ours(hive) {
        remove_treat_as(hive)?;
    }
    for c in &CLASSES {
        for key in [c.prog_id, c.prog_id_current] {
            // A ProgID key that existed before us is left: only remove it when it was ours
            // (recorded) or still names our class.
            let names_us = open(
                hive.write_root,
                &hive.write(&format!(r"{key}\CLSID")),
                KEY_READ,
            )
            .and_then(|k| get(&k, ""))
            .is_some_and(|v| v.eq_ignore_ascii_case(&guid_string(c.clsid)));
            if record.iter().any(|r| r == key) || names_us {
                delete_tree(hive.write_root, &hive.write(key))?;
            }
        }
    }
    delete_tree(hive.write_root, &hive.write(&class_3d()))?;
    delete_tree(hive.write_root, &hive.write(&our_class()))
}

/// The executable a `LocalServer32` command starts: the quoted path at its start, as
/// [`register`] writes it, or an unquoted command that is a lone `.exe` path. Anything else
/// (an unquoted path followed by arguments, which Windows itself has to guess at) is `None`, and
/// a registration whose server cannot be read is never taken for stale.
pub fn server_exe(command: &str) -> Option<&str> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest
            .split_once('"')
            .map(|(exe, _)| exe)
            .filter(|e| !e.is_empty());
    }
    let lone_exe =
        !command.contains(char::is_whitespace) && command.to_ascii_lowercase().ends_with(".exe");
    lone_exe.then_some(command)
}

/// Whether a server started by `command` is gone: its executable does not exist on a drive (or
/// share) that does. A drive that is not there at all (a removed USB stick, an unreachable
/// network share) says nothing about the executable, so its registration is kept. `exists`
/// stands in for [`Path::exists`] in the tests.
pub fn is_stale(command: &str, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(exe) = server_exe(command).map(Path::new) else {
        return false;
    };
    let Some(root) = exe.ancestors().last().filter(|_| exe.is_absolute()) else {
        return false;
    };
    exists(root) && !exists(exe)
}

/// Whether `command` starts the executable `exe`, compared as Windows compares paths.
pub fn serves_from(command: &str, exe: &Path) -> bool {
    let normal = |path: &str| path.replace('/', "\\").to_lowercase();
    server_exe(command).is_some_and(|server| normal(server) == normal(&exe.to_string_lossy()))
}

/// The `LocalServer32` commands of this app's classes in `hive`.
fn server_commands(hive: &Hive) -> Vec<String> {
    [our_class(), class_3d()]
        .iter()
        .filter_map(|class| {
            read_string(
                hive.write_root,
                &hive.write(&format!(r"{class}\LocalServer32")),
                "",
            )
        })
        .collect()
}

/// [`unregister`] `hive` when one of this app's classes there has a server command `matches`;
/// whether it did.
fn unregister_where(hive: &Hive, matches: impl Fn(&str) -> bool) -> windows::core::Result<bool> {
    if !server_commands(hive).iter().any(|c| matches(c)) {
        return Ok(false);
    }
    unregister(hive)?;
    Ok(true)
}

/// Remove this app's registration from `hive` when its server is gone (see [`is_stale`]), so
/// that Office stops starting a deleted executable and ChemDraw's class loses its `TreatAs`.
/// Whether it did. Nothing is registered in its place: that is the installer's job.
pub fn unregister_if_stale(
    hive: &Hive,
    exists: impl Fn(&Path) -> bool,
) -> windows::core::Result<bool> {
    unregister_where(hive, |command| is_stale(command, &exists))
}

/// The keys under `HKEY_USERS` that hold a loaded user's classes (`<SID>_Classes`).
fn loaded_user_classes() -> Vec<String> {
    let Some(users) = open(HKEY_USERS, "", KEY_READ) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for index in 0.. {
        // Key names are at most 255 characters.
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        // SAFETY: `name` is a buffer of `len` characters; the other outputs are not asked for.
        let e = unsafe {
            RegEnumKeyExW(
                users.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        // ERROR_NO_MORE_ITEMS at the end; any other error ends the list too.
        if e != ERROR_SUCCESS {
            break;
        }
        let key = String::from_utf16_lossy(&name[..len as usize]);
        if key.ends_with("_Classes") {
            keys.push(key);
        }
    }
    keys
}

/// Remove this app's registration from every loaded user's classes that serves from `exe`
/// (the executable being uninstalled); how many users lost theirs. A user whose classes cannot
/// be written (no administrator rights) is skipped. See the module documentation for why.
pub fn unregister_other_users(exe: &Path) -> usize {
    loaded_user_classes()
        .iter()
        .filter(|key| {
            unregister_where(&Hive::loaded_user(key), |command| serves_from(command, exe))
                .unwrap_or(false)
        })
        .count()
}

/// The start-up check: remove the current user's registration when its executable is gone (see
/// [`unregister_if_stale`]). Whether it did.
pub fn unregister_current_user_if_stale() -> Result<bool, String> {
    unregister_if_stale(&Hive::current_user(), Path::exists).map_err(|e| e.to_string())
}

/// The command for `--register-ole`: register this executable for the current user.
pub fn register_current_exe(extra_args: &str) -> Result<Registered, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    register(&Hive::current_user(), &exe, extra_args).map_err(|e| e.to_string())
}

/// The command for `--unregister-ole`: unregister the current user, then every other loaded
/// user whose registration serves from this executable (see [`unregister_other_users`]); how
/// many other users lost theirs.
pub fn unregister_current_user() -> Result<usize, String> {
    unregister(&Hive::current_user()).map_err(|e| e.to_string())?;
    let others = std::env::current_exe()
        .map(|exe| unregister_other_users(&exe))
        .unwrap_or(0);
    Ok(others)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch hive under `HKCU\Software\OpenDrawChemistryTest\<name>-<pid>`, removed on drop.
    struct Scratch(Hive, String);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = format!(
                r"Software\OpenDrawChemistryTest\{name}-{}",
                std::process::id()
            );
            // As in the real classes root, CLSID exists before us.
            create(HKEY_CURRENT_USER, &join(&path, "CLSID")).unwrap();
            Scratch(Hive::scratch(&path), path)
        }

        fn exists(&self, sub: &str) -> bool {
            open(HKEY_CURRENT_USER, &join(&self.1, sub), KEY_READ).is_some()
        }

        fn value(&self, sub: &str, name: &str) -> Option<String> {
            open(HKEY_CURRENT_USER, &join(&self.1, sub), KEY_READ).and_then(|k| get(&k, name))
        }

        /// Pretend ChemDraw is installed, as its installer registers it.
        fn install_chemdraw(&self) {
            let (k, _) = create(
                HKEY_CURRENT_USER,
                &join(&self.1, &format!(r"{}\LocalServer32", chemdraw_class())),
            )
            .unwrap();
            set_str(&k, "", r"C:\ChemDraw\ChemDraw.exe").unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = delete_tree(HKEY_CURRENT_USER, &self.1);
            // Only removed once empty: a concurrent test's key keeps it.
            // SAFETY: valid root and path.
            unsafe {
                let _ = RegDeleteKeyW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(r"Software\OpenDrawChemistryTest"),
                );
            }
        }
    }

    #[test]
    fn chemdraw_is_detected_by_its_server_or_prog_id() {
        let s = Scratch::new("detect");
        assert!(!chemdraw_installed(&s.0));
        s.install_chemdraw();
        assert!(chemdraw_installed(&s.0));

        let t = Scratch::new("detect-progid");
        create(
            HKEY_CURRENT_USER,
            &join(&t.1, r"ChemDraw_x64.Document.6.0\CLSID"),
        )
        .unwrap();
        assert!(chemdraw_installed(&t.0));
    }

    #[test]
    fn our_own_treat_as_does_not_count_as_chemdraw() {
        let s = Scratch::new("own-treatas");
        register(&s.0, Path::new(r"C:\app\odc.exe"), "").unwrap();
        assert!(!chemdraw_installed(&s.0));
    }

    #[test]
    fn without_chemdraw_its_class_is_treated_as_ours_and_unregister_restores() {
        let s = Scratch::new("no-chemdraw");
        let r = register(&s.0, Path::new(r"C:\app\odc.exe"), "").unwrap();
        assert!(r.treat_as);
        let class = our_class();
        assert_eq!(
            s.value(&format!(r"{class}\LocalServer32"), "").as_deref(),
            Some(r#""C:\app\odc.exe""#)
        );
        assert_eq!(
            s.value(&format!(r"{}\TreatAs", chemdraw_class()), "")
                .as_deref(),
            Some(guid_string(CLSID).as_str())
        );
        assert_eq!(
            s.value(&format!(r"{PROG_ID}\CLSID"), "").as_deref(),
            Some(guid_string(CLSID).as_str())
        );
        assert!(s.exists(&format!(r"{class}\Insertable")));
        assert_eq!(
            s.value(&format!(r"{class}\Verb\0"), "").as_deref(),
            Some("&Edit,0,2")
        );

        // The 3D class is served by the same command, under its own ProgIDs.
        let class3 = class_3d();
        assert_eq!(
            s.value(&format!(r"{class3}\LocalServer32"), "").as_deref(),
            Some(r#""C:\app\odc.exe""#)
        );
        assert_eq!(
            s.value(&format!(r"{PROG_ID_3D}\CLSID"), "").as_deref(),
            Some(guid_string(CLSID_3D).as_str())
        );
        assert_eq!(
            s.value(&format!(r"{class3}\ProgID"), "").as_deref(),
            Some(PROG_ID_3D)
        );
        assert!(s.exists(&format!(r"{class3}\Insertable")));
        assert_eq!(
            s.value(&format!(r"{class3}\Verb\0"), "").as_deref(),
            Some("&Edit,0,2")
        );
        assert_eq!(
            s.value(&format!(r"{PROG_ID_3D_CURRENT}\CurVer"), "")
                .as_deref(),
            Some(PROG_ID_3D)
        );

        // Registering twice is harmless and still unregisters fully.
        register(&s.0, Path::new(r"C:\app\odc.exe"), "").unwrap();
        unregister(&s.0).unwrap();
        for key in [
            class,
            class3,
            chemdraw_class(),
            PROG_ID.into(),
            PROG_ID_CURRENT.into(),
            PROG_ID_3D.into(),
            PROG_ID_3D_CURRENT.into(),
        ] {
            assert!(!s.exists(&key), "{key} left behind");
        }
        assert!(
            is_empty(HKEY_CURRENT_USER, &join(&s.1, "CLSID")),
            "nothing is left among the classes"
        );
    }

    #[test]
    fn with_chemdraw_nothing_of_chemdraws_is_touched() {
        let s = Scratch::new("with-chemdraw");
        s.install_chemdraw();
        let r = register(&s.0, Path::new(r"C:\app\odc.exe"), "--x").unwrap();
        assert!(!r.treat_as);
        assert!(!s.exists(&format!(r"{}\TreatAs", chemdraw_class())));
        assert_eq!(
            s.value(&format!(r"{}\LocalServer32", our_class()), "")
                .as_deref(),
            Some(r#""C:\app\odc.exe" --x"#)
        );
        unregister(&s.0).unwrap();
        // ChemDraw's own registration survives.
        assert!(s.exists(&format!(r"{}\LocalServer32", chemdraw_class())));
        assert!(!s.exists(&our_class()));
    }

    #[test]
    fn the_server_executable_is_read_from_a_quoted_or_lone_command() {
        assert_eq!(
            server_exe(r#""C:\Program Files\ODC\odc.exe" --x"#),
            Some(r"C:\Program Files\ODC\odc.exe")
        );
        assert_eq!(
            server_exe(r#""C:\ﾃｽﾄ 化学\odc.exe""#),
            Some(r"C:\ﾃｽﾄ 化学\odc.exe")
        );
        assert_eq!(server_exe(r"C:\odc\odc.exe"), Some(r"C:\odc\odc.exe"));
        // Windows would have to guess where an unquoted path with arguments ends.
        assert_eq!(server_exe(r"C:\Program Files\odc.exe -x"), None);
        assert_eq!(server_exe(r#""""#), None);
        assert_eq!(server_exe(r#""C:\unterminated"#), None);
        assert_eq!(server_exe(""), None);
    }

    #[test]
    fn a_server_is_stale_only_when_its_drive_is_there_and_it_is_not() {
        let command = r#""C:\Program Files\ODC\odc.exe" -x"#;
        let on = |present: &'static [&'static str]| {
            move |p: &Path| present.iter().any(|q| Path::new(q) == p)
        };
        // Uninstalled: the drive is there, the executable is not.
        assert!(is_stale(command, on(&[r"C:\"])));
        assert!(!is_stale(
            command,
            on(&[r"C:\", r"C:\Program Files\ODC\odc.exe"])
        ));
        // A drive or share that is not there says nothing.
        assert!(!is_stale(command, on(&[])));
        assert!(is_stale(r#""\\srv\share\odc.exe""#, on(&[r"\\srv\share\"])));
        assert!(!is_stale(r#""\\srv\share\odc.exe""#, on(&[])));
        // What cannot be read, or is relative, is left alone.
        assert!(!is_stale(r"C:\Program Files\odc.exe -x", on(&[r"C:\"])));
        assert!(!is_stale(r#""odc.exe""#, on(&[r"C:\"])));
    }

    #[test]
    fn serving_from_compares_paths_as_windows_does() {
        let exe = Path::new(r"C:\Program Files\ODC\odc.exe");
        assert!(serves_from(
            r#""c:/program files/odc/ODC.EXE" -Embedding"#,
            exe
        ));
        assert!(!serves_from(r#""C:\Other\odc.exe""#, exe));
        assert!(!serves_from("", exe));
    }

    #[test]
    fn a_registration_whose_executable_is_gone_is_removed() {
        let s = Scratch::new("stale-exe");
        register(&s.0, Path::new(r"C:\gone\odc.exe"), "").unwrap();
        let drive_only = |p: &Path| p == Path::new(r"C:\");
        let everything = |_: &Path| true;
        assert!(!unregister_if_stale(&s.0, everything).unwrap());
        assert!(s.exists(&our_class()));
        assert!(unregister_if_stale(&s.0, drive_only).unwrap());
        for key in [our_class(), class_3d(), chemdraw_class(), PROG_ID.into()] {
            assert!(!s.exists(&key), "{key} left behind");
        }
        // Nothing registered: nothing to do.
        assert!(!unregister_if_stale(&s.0, drive_only).unwrap());
    }

    #[test]
    fn only_a_registration_serving_from_the_given_executable_is_removed() {
        let s = Scratch::new("serves-from");
        register(&s.0, Path::new(r"C:\a\odc.exe"), "").unwrap();
        let other = Path::new(r"C:\b\odc.exe");
        assert!(!unregister_where(&s.0, |c| serves_from(c, other)).unwrap());
        assert!(s.exists(&our_class()));
        let same = Path::new(r"c:\A\ODC.exe");
        assert!(unregister_where(&s.0, |c| serves_from(c, same)).unwrap());
        assert!(!s.exists(&our_class()));
        assert!(!s.exists(&format!(r"{}\TreatAs", chemdraw_class())));
    }

    #[test]
    fn a_treat_as_from_before_chemdraw_was_installed_is_undone() {
        let s = Scratch::new("stale");
        assert!(register(&s.0, Path::new(r"C:\a.exe"), "").unwrap().treat_as);
        s.install_chemdraw();
        let r = register(&s.0, Path::new(r"C:\a.exe"), "").unwrap();
        assert!(r.removed_stale_treat_as);
        assert!(!s.exists(&format!(r"{}\TreatAs", chemdraw_class())));
        assert!(s.exists(&format!(r"{}\LocalServer32", chemdraw_class())));
    }
}
