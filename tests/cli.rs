//! Locks sgdkx's observable behaviour. Each test runs the real binary in a scratch root (its own
//! HOME, data dir, PATH of fake tools and a local stand-in for GitHub) and compares a transcript
//! of outputs, exit codes, requests and files with `tests/golden/<test>.txt`.
//! `UPDATE_GOLDEN=1 cargo test` rewrites the golden files.
#![cfg(target_os = "macos")]

use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

// --- a stand-in for github.com and api.github.com ----------------------------------------------

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

struct Server {
    url: String,
    files: Files,
    log: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (files, log): (Files, Arc<Mutex<Vec<String>>>) = Default::default();
        let (f, l) = (files.clone(), log.clone());
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                serve(s, &f, &l);
            }
        });
        Server { url, files, log }
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_string(), body.into());
    }

    fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

fn serve(mut s: TcpStream, files: &Files, log: &Mutex<Vec<String>>) {
    let mut req = Vec::new();
    let mut buf = [0u8; 4096];
    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let req = String::from_utf8_lossy(&req);
    let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
    log.lock().unwrap().push(path.clone());
    let (status, body) = match files.lock().unwrap().get(&path) {
        Some(b) => ("200 OK", b.clone()),
        None => ("404 Not Found", b"Not Found".to_vec()),
    };
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(&body);
}

// --- fixtures ----------------------------------------------------------------------------------

/// `(path, contents, executable)`
type Entry = (String, String, bool);

fn entry(path: &str, text: &str, exec: bool) -> Entry {
    (path.to_string(), text.to_string(), exec)
}

fn tar_gz(entries: &[Entry]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut b = tar::Builder::new(gz);
    for (path, text, exec) in entries {
        let mut h = tar::Header::new_gnu();
        h.set_size(text.len() as u64);
        h.set_mode(if *exec { 0o755 } else { 0o644 });
        h.set_cksum();
        b.append_data(&mut h, path, text.as_bytes()).unwrap();
    }
    b.into_inner().unwrap().finish().unwrap()
}

fn zip(entries: &[Entry]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, text, exec) in entries {
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(if *exec {
            0o755
        } else {
            0o644
        });
        z.start_file(path.as_str(), opts).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn plat() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "macos-arm64"
    } else {
        "macos-x86_64"
    }
}

fn blastem_asset_prefix() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "BlastEm-macOS-arm64-"
    } else {
        "BlastEm-macOS-x86_64-"
    }
}

const GCC: &str = "#!/bin/sh\necho 13.2.0\n";
const GDB: &str = "#!/bin/sh\n\
    if [ \"$1\" = --version ]; then echo 'GNU gdb (GDB) 16.2'; echo 'Copyright'; exit 0; fi\n\
    echo \"gdb ran with: $*\"\nexit 3\n";

fn fake_blastem(version: &str) -> String {
    format!(
        "#!/bin/sh\n\
         if [ \"$1\" = -v ]; then echo 'blastem {version}'; exit 0; fi\n\
         echo \"blastem {version} ran with: $*\"\nexit 4\n"
    )
}

/// `make -nwB` prints a dry run with C compiles (one with a space in its name), a dependency
/// pass, an asm file and a non-compile line; any other call reports what it was given.
const MAKE: &str = r#"#!/bin/sh
if [ "$1" = -nwB ]; then
  [ -f nocc ] && exit 0
  echo "make: Entering directory '$PWD'"
  echo "mkdir -p out/src"
  echo "m68k-elf-gcc -m68000 -Wall -O3 -Iinc -I$GDK/inc -c src/main.c -o out/src/main.o"
  echo "m68k-elf-gcc -m68000 -E -MD -c src/main.c -o out/src/main.d"
  echo "  m68k-elf-gcc -m68000 -c src/my file.c -o out/src/my file.o"
  echo "/opt/gcc/bin/m68k-elf-gcc -m68000 -c src/other.c -o out/src/other.o"
  echo "m68k-elf-gcc -m68000 -c src/boot/sega.s -o out/sega.o"
  echo "java -jar $GDK/bin/rescomp.jar res/resources.res"
  exit 0
fi
echo "make ran with: $*"
echo "GDK=$GDK"
echo "PATH=$PATH"
exit ${FAKE_MAKE_EXIT:-0}
"#;

const OPEN: &str = "#!/bin/sh\necho \"$*\" >> \"$HOME/opened\"\n";

fn sgdk_bundle(tag: &str) -> Vec<Entry> {
    vec![
        entry(
            "SGDK/makefile.gen",
            &format!("# makefile.gen {tag}\n"),
            false,
        ),
        entry("SGDK/bin/rescomp", "#!/bin/sh\n", true),
        entry("SGDK/lib/libmd.a", tag, false),
        entry("SGDK/inc/genesis.h", "", false),
        entry("SGDK/sample/readme.txt", "", false),
        entry(
            "SGDK/sample/basics/hello-world/src/main.c",
            "int main() {}\n",
            false,
        ),
        entry(
            "SGDK/sample/basics/hello-world/res/resources.res",
            "",
            false,
        ),
        entry(
            "SGDK/sample/basics/hello-world/Makefile",
            "# the sample's own\n",
            false,
        ),
        entry("SGDK/sample/game/demo/src/main.c", "", false),
        entry("SGDK/sample/game/demo/inc/game.h", "", false),
    ]
}

/// The release repos sgdkx downloads from, as GitHub would serve them.
fn publish(s: &Server) {
    let p = plat();
    s.put(
        &format!(
            "/ulalume/m68k-toolchain-builds/releases/download/gcc13.2.0-1/\
             m68k-elf-toolchain-gcc13.2.0-{p}.tar.gz"
        ),
        tar_gz(&[
            entry("m68k-elf-toolchain/bin/m68k-elf-gcc", GCC, true),
            entry("m68k-elf-toolchain/lib/gcc/x", "", false),
        ]),
    );
    s.put(
        &format!("/ulalume/m68k-toolchain-builds/releases/download/gdb16.2-1/m68k-elf-gdb-16.2-{p}.tar.gz"),
        tar_gz(&[entry("m68k-elf-gdb/bin/m68k-elf-gdb", GDB, true)]),
    );
    s.put(
        &format!("/ulalume/jre-builds/releases/download/jdk21-1/jre-{p}.tar.gz"),
        tar_gz(&[
            entry("jre/bin/java", "#!/bin/sh\n", true),
            entry(
                "jre/release",
                "IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"21.0.11\"\n",
                false,
            ),
        ]),
    );

    let sgdk = "ulalume/sgdk-native-builds";
    s.put(
        &format!("/api/repos/{sgdk}/releases?per_page=100"),
        json!([
            { "tag_name": "v2.11", "created_at": "2026-01-01T00:00:00Z", "draft": false },
            { "tag_name": "master-aaaa", "created_at": "2026-11-20T09:00:00Z", "draft": false },
            { "tag_name": "master-cccc", "created_at": "2026-11-22T09:00:00Z", "draft": true },
            { "tag_name": "master-bbbb", "created_at": "2026-11-21T09:00:00Z", "draft": false },
        ])
        .to_string(),
    );
    for tag in ["master-bbbb", "master-aaaa", "v2.11"] {
        let dl = format!("/{sgdk}/releases/download/{tag}");
        s.put(
            &format!("{dl}/sgdk-{tag}-{p}.tar.gz"),
            tar_gz(&sgdk_bundle(tag)),
        );
        if tag != "v2.11" {
            s.put(
                &format!("{dl}/sgdk-docs-{tag}.tar.gz"),
                tar_gz(&[entry("html/index.html", tag, false)]),
            );
        }
    }

    for (repo, tag, version) in [
        ("ulalume/blastem", "build-111", "0.6.3-pre-111"),
        ("ulalume/blastem", "build-000", "0.6.3-pre-000"),
        ("ulalume/blastem-builds", "nightly-222", "0.6.3-pre-222"),
    ] {
        let asset = format!("{}{tag}.zip", blastem_asset_prefix());
        let dl = format!("/{repo}/releases/download/{tag}/{asset}");
        s.put(
            &dl,
            zip(&[
                entry(
                    "BlastEm.app/Contents/MacOS/blastem",
                    &fake_blastem(version),
                    true,
                ),
                entry("BlastEm.app/Contents/Resources/default.cfg", "", false),
                entry("__MACOSX/BlastEm.app/Contents/MacOS/blastem", "", false),
            ]),
        );
        let release = json!({
            "tag_name": tag,
            "assets": [
                { "name": "SHA256SUMS", "browser_download_url": format!("{}/nope", s.url) },
                { "name": asset, "browser_download_url": format!("{}{dl}", s.url) },
            ],
        })
        .to_string();
        s.put(
            &format!("/api/repos/{repo}/releases/tags/{tag}"),
            release.clone(),
        );
        if tag != "build-000" {
            s.put(&format!("/api/repos/{repo}/releases/latest"), release);
        }
    }
}

// --- the scratch root and its transcript -------------------------------------------------------

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    server: Server,
    out: String,
    /// Extra environment for the next runs.
    vars: Vec<(String, String)>,
    /// Run without `$SGDKX_DATA_DIR` (data in `$HOME/.sgdkx/data`).
    home_data: bool,
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        for d in ["bin", "home", "work", "tmp"] {
            fs::create_dir(root.join(d)).unwrap();
        }
        write_exec(&root.join("bin/make"), MAKE);
        write_exec(&root.join("bin/open"), OPEN);
        let server = Server::start();
        publish(&server);
        Env {
            _tmp: tmp,
            root,
            server,
            out: String::new(),
            vars: Vec::new(),
            home_data: false,
        }
    }

    fn data(&self) -> PathBuf {
        if self.home_data {
            self.root.join("home/.sgdkx/data")
        } else {
            self.root.join("data")
        }
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    /// Run `sgdkx args...` and add its output and exit code to the transcript.
    fn run(&mut self, args: &[&str]) -> i32 {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sgdkx"));
        cmd.args(args)
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("SGDKX_GITHUB_URL", &self.server.url)
            .envs(self.vars.iter().map(|(k, v)| (k, v)))
            .current_dir(self.work())
            .stdin(Stdio::null());
        if !self.home_data {
            cmd.env("SGDKX_DATA_DIR", self.root.join("data"));
        }
        let o = cmd.output().unwrap();
        let code = o.status.code().unwrap_or(-1);
        self.say(&format!("$ sgdkx {}", args.join(" ")));
        self.say(&String::from_utf8_lossy(&o.stdout));
        if !o.stderr.is_empty() {
            self.say("--- stderr");
            self.say(&String::from_utf8_lossy(&o.stderr));
        }
        if code != 0 {
            self.say(&format!("--- exit {code}"));
        }
        code
    }

    fn say(&mut self, text: &str) {
        self.out.push_str(text);
        if !text.is_empty() && !text.ends_with('\n') {
            self.out.push('\n');
        }
    }

    /// Add the requests made since the last call to the transcript.
    fn requests(&mut self) {
        let log = self.server.take_log();
        self.say("--- requests");
        for r in log {
            self.say(&format!("GET {r}"));
        }
    }

    /// Add every entry under `dir` to the transcript, with small files' contents.
    fn tree(&mut self, dir: &Path) {
        self.say(&format!("--- tree {}", dir.display()));
        let mut lines = Vec::new();
        list(dir, dir, &mut lines);
        for l in lines {
            self.say(&l);
        }
    }

    fn file(&mut self, path: &Path) {
        let text = fs::read_to_string(path).unwrap_or_else(|e| format!("({e})"));
        self.say(&format!("--- file {}", path.display()));
        self.say(&text);
    }

    /// Compare the transcript with `tests/golden/<name>.txt`.
    fn check(&self, name: &str) {
        let got = self
            .out
            .replace(self.root.to_str().unwrap(), "$ROOT")
            .replace(&self.server.url, "$SERVER")
            .replace(plat(), "$PLAT")
            .replace(blastem_asset_prefix(), "$BLASTEM_ASSET-")
            .replace(env!("CARGO_PKG_VERSION"), "$VERSION");
        let got = hide_random_suffix(&got, ".staging-");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.txt"));
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &got).unwrap();
            return;
        }
        let want = fs::read_to_string(&path).unwrap_or_default();
        if got != want {
            let at = got
                .lines()
                .zip(want.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(got.lines().count().min(want.lines().count()));
            panic!(
                "{name}: output differs from {} at line {}\n--- got:\n{}\n--- want:\n{}",
                path.display(),
                at + 1,
                got.lines().nth(at).unwrap_or("<end>"),
                want.lines().nth(at).unwrap_or("<end>")
            );
        }
    }
}

/// `.staging-Ab12Cd` -> `.staging-XXXXXX` (tempfile's random part).
fn hide_random_suffix(text: &str, marker: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(marker) {
        let (head, tail) = rest.split_at(i + marker.len());
        out.push_str(head);
        out.push_str("XXXXXX");
        rest = tail.get(6..).unwrap_or("");
    }
    out + rest
}

fn write_exec(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn list(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        out.push("(missing)".into());
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let rel = p.strip_prefix(base).unwrap().display().to_string();
        let meta = fs::symlink_metadata(&p).unwrap();
        if meta.file_type().is_symlink() {
            out.push(format!("{rel} -> {}", fs::read_link(&p).unwrap().display()));
        } else if meta.is_dir() {
            out.push(format!("{rel}/"));
            list(base, &p, out);
        } else {
            let exec = if meta.permissions().mode() & 0o111 != 0 {
                " *"
            } else {
                ""
            };
            out.push(format!("{rel}{exec}"));
            let text = fs::read(&p).unwrap();
            if !text.is_empty() && text.len() < 400 && !rel.ends_with("blastem") && exec.is_empty()
            {
                for l in String::from_utf8_lossy(&text).lines() {
                    out.push(format!("    | {l}"));
                }
            }
        }
    }
}

/// An SGDK folder you built yourself.
fn local_sgdk(dir: &Path, libmd: bool) {
    write(&dir.join("makefile.gen"), "# local\n");
    write_exec(&dir.join("bin/rescomp"), "#!/bin/sh\n");
    write(&dir.join("sample/basics/hello-world/src/main.c"), "");
    write(&dir.join(".git/HEAD"), "ref: refs/heads/master\n");
    if libmd {
        write(&dir.join("lib/libmd.a"), "local");
    }
}

// --- tests -------------------------------------------------------------------------------------

#[test]
fn help_and_bad_input() {
    let mut e = Env::new();
    for args in [
        &["--help"][..],
        &["-h"],
        &["--version"],
        &["help", "install"],
        &["install", "--help"],
        &["install", "sgdk", "--help"],
        &["install", "blastem", "--help"],
        &["rollback", "--help"],
        &["new", "--help"],
        &["make", "--help"],
        &["blastem", "--help"],
        &["gdb", "--help"],
        &["compile-commands", "--help"],
        &["versions", "--help"],
        &["doc", "--help"],
        &["open", "--help"],
        &["uninstall", "--help"],
        // bad input
        &["bogus"],
        &["rollback"],
        &["rollback", "toolchain"],
        &["install", "-s", "v2.11", "blastem"],
        &["install", "blastem", "a", "b"],
        &["install", "sgdk", "v2.11", "--path", "x"],
        &["install", "blastem", "--path", "x", "--force"],
        &["install", "blastem", "--path"],
        &["new"],
        &["uninstall", "--nope"],
        &["versions", "extra"],
    ] {
        e.run(args);
    }
    e.requests();
    e.check("help_and_bad_input");
}

#[test]
fn nothing_installed() {
    let mut e = Env::new();
    for args in [
        &[][..],
        &["versions"],
        &["doc"],
        &["open"],
        &["make"],
        &["gdb", "out/rom.out"],
        &["blastem", "out/rom.bin"],
        &["compile-commands"],
        &["new", "game"],
        &["rollback", "sgdk"],
        &["rollback", "blastem"],
        &["uninstall"],
        &["uninstall", "--yes"],
    ] {
        e.run(args);
    }
    e.requests();
    e.tree(&e.root.clone());
    e.check("nothing_installed");
}

#[test]
fn doctor_without_make() {
    let mut e = Env::new();
    fs::remove_file(e.root.join("bin/make")).unwrap();
    e.run(&[]);
    e.check("doctor_without_make");
}

#[test]
fn install_everything() {
    let mut e = Env::new();
    e.run(&["install"]);
    e.requests();
    e.tree(&e.data());
    e.run(&["install"]);
    e.requests();
    e.run(&["versions"]);
    e.run(&[]);
    e.requests();
    e.check("install_everything");
}

#[test]
fn install_switch_and_rollback() {
    let mut e = Env::new();
    e.run(&["install", "-s", "v2.11", "-b", "build-000"]);
    e.run(&["install", "-s", "master", "-b", "latest"]);
    e.requests();
    e.run(&["versions"]);
    e.run(&["rollback", "sgdk"]);
    e.run(&["rollback", "blastem"]);
    e.run(&["versions"]);
    e.file(&e.data().join("config.toml"));
    e.run(&["rollback", "sgdk"]);
    e.run(&["install", "sgdk", "master-bbbb"]);
    e.run(&["install", "sgdk", "master-bbbb", "--force"]);
    e.run(&["install", "sgdk"]);
    e.requests();
    e.run(&["install", "blastem", "nightly"]);
    e.run(&["install", "blastem", "nightly-222"]);
    e.run(&["install", "blastem", "build-111", "--force"]);
    e.run(&["install", "blastem"]);
    e.requests();
    e.run(&["versions"]);
    e.tree(&e.data());
    e.check("install_switch_and_rollback");
}

#[test]
fn install_failures() {
    let mut e = Env::new();
    e.run(&["install", "sgdk", "master-dead"]);
    e.run(&["install", "blastem", "build-dead"]);
    e.requests();
    e.tree(&e.data());
    // a broken BlastEm release goes in only when nothing else is installed
    let asset = format!("{}build-111.zip", blastem_asset_prefix());
    e.server.put(
        &format!("/ulalume/blastem/releases/download/build-111/{asset}"),
        zip(&[entry(
            "BlastEm.app/Contents/MacOS/blastem",
            "#!/bin/sh\nexit 1\n",
            true,
        )]),
    );
    e.run(&["install", "blastem", "build-000"]);
    e.run(&["install", "blastem", "build-111"]);
    e.run(&["install", "blastem", "build-111", "--force"]);
    e.run(&["versions"]);
    e.requests();
    e.check("install_failures");
}

#[test]
fn install_missing_optional_components() {
    let mut e = Env::new();
    let p = plat();
    for path in [
        format!(
            "/ulalume/m68k-toolchain-builds/releases/download/gdb16.2-1/m68k-elf-gdb-16.2-{p}.tar.gz"
        ),
        format!("/ulalume/jre-builds/releases/download/jdk21-1/jre-{p}.tar.gz"),
    ] {
        e.server.put(&path, tar_gz(&[entry("other/x", "", false)]));
    }
    e.server
        .files
        .lock()
        .unwrap()
        .remove("/api/repos/ulalume/blastem/releases/latest");
    e.run(&["install", "-s", "v2.11"]);
    e.requests();
    e.tree(&e.data());
    e.run(&["versions"]);
    e.check("install_missing_optional_components");
}

#[test]
fn local_builds() {
    let mut e = Env::new();
    let w = e.work();
    local_sgdk(&w.join("my-sgdk"), false);
    write_exec(&w.join("blastem-src/blastem"), &fake_blastem("local-1"));
    for f in [
        "default.cfg",
        "rom.db",
        "blastem.c",
        "libSDL2.dylib",
        "shaders/crt.glsl",
        "obj/vdp.o",
    ] {
        write(&w.join("blastem-src").join(f), "x");
    }
    write(&w.join("README"), "not a program");

    e.run(&["install", "sgdk", "--path", "my-sgdk"]);
    e.run(&["install", "sgdk", "--path", "README"]);
    e.run(&["install", "sgdk", "--path", "nowhere"]);
    e.run(&["install", "blastem", "--path", "README"]);
    e.run(&["install", "blastem", "--path", "blastem-src"]);
    e.run(&["versions"]);
    e.run(&["install", "sgdk", "master-aaaa"]);
    local_sgdk(&w.join("my-sgdk"), true);
    e.run(&["install", "sgdk", "--path", "my-sgdk"]);
    write_exec(&w.join("blastem-src/blastem"), &fake_blastem("local-2"));
    e.run(&["install", "blastem", "--path", "blastem-src/blastem"]);
    e.run(&["versions"]);
    e.run(&["rollback", "sgdk"]);
    e.run(&["rollback", "blastem"]);
    e.run(&["versions"]);
    e.requests();
    e.tree(&e.data());
    e.check("local_builds");
}

/// A data dir written by an older sgdkx: no source files, more keys in config.toml.
#[test]
fn old_install() {
    let mut e = Env::new();
    let data = e.data();
    for (path, text) in sgdk_bundle("v2.10").iter().map(|(p, t, _)| (p, t)) {
        write(&data.join(path), text);
    }
    write_exec(&data.join("SGDK/bin/rescomp"), "#!/bin/sh\n");
    write(
        &data.join("config.toml"),
        "sgdk = { version = \"v2.10\", path = \"/old\" }\ntoolchain = \"/y\"\n\n[emulator]\nx = 1\n",
    );
    write_exec(&data.join("blastem/blastem"), &fake_blastem("0.6.2"));
    e.run(&["versions"]);
    e.run(&["install", "sgdk", "v2.11"]);
    e.file(&data.join("config.toml"));
    e.file(&data.join("SGDK.prev/sgdkx-source.toml"));
    e.run(&["install", "blastem", "build-111"]);
    e.run(&["versions"]);
    e.requests();
    e.check("old_install");
}

#[test]
fn new_project() {
    let mut e = Env::new();
    e.run(&["install"]);
    e.server.take_log();
    e.run(&["new", "mygame", "-t", "basics/hello-world"]);
    let project = e.work().join("mygame");
    e.tree(&project);
    for f in [
        "Makefile",
        ".vscode/c_cpp_properties.json",
        ".vscode/launch.json",
        ".vscode/tasks.json",
        "compile_commands.json",
    ] {
        e.file(&project.join(f));
    }
    e.run(&["new", "mygame", "-t", "basics/hello-world"]);
    e.run(&["new", "other", "-t", "nope"]);
    e.run(&["new", "other"]);
    e.run(&["new", "second", "--template", "game/demo"]);
    e.file(&e.work().join("second/compile_commands.json"));
    e.run(&["compile-commands", "-p", "mygame"]);
    write(&e.work().join("mygame/compile_commands.json"), "stale");
    e.run(&["compile-commands", "--path", "mygame/src"]);
    write(&e.work().join("mygame/nocc"), "");
    e.run(&["compile-commands", "--path", "mygame"]);
    e.file(&e.work().join("mygame/compile_commands.json"));
    e.run(&["compile-commands", "-p", "nowhere"]);
    e.run(&["compile-commands", "-p", "mygame/Makefile"]);
    e.requests();
    e.check("new_project");
}

#[test]
fn new_without_toolchain_or_templates() {
    let mut e = Env::new();
    let data = e.data();
    for (path, text, _) in sgdk_bundle("v2.11") {
        if !path.contains("/sample/") {
            write(&data.join(path), &text);
        }
    }
    e.run(&["new", "game", "-t", "basics/hello-world"]);
    for (path, text, _) in sgdk_bundle("v2.11") {
        write(&data.join(path), &text);
    }
    e.run(&["new", "game", "-t", "basics/hello-world"]);
    e.file(&e.work().join("game/compile_commands.json"));
    e.check("new_without_toolchain_or_templates");
}

#[test]
fn pass_through_commands() {
    let mut e = Env::new();
    e.run(&["install"]);
    e.vars.push(("FAKE_MAKE_EXIT".into(), "2".into()));
    e.run(&["make", "-j8", "debug", "OPT=-O0", "--keep-going", "a b"]);
    e.vars.clear();
    e.run(&["make"]);
    e.run(&["gdb", "out/rom.out", "-ex", "target remote :1234"]);
    e.run(&["blastem", "-d", "out/rom.bin"]);
    e.run(&["blastem", "--rollback"]);
    e.run(&["doc"]);
    e.run(&["open"]);
    // `open` does not wait for the opener
    let opened = e.root.join("home/opened");
    for _ in 0..100 {
        if fs::read_to_string(&opened).is_ok_and(|s| s.lines().count() == 2) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    e.file(&opened);
    fs::remove_file(e.data().join("SGDK/doc/html/index.html")).unwrap();
    e.run(&["doc"]);
    e.run(&[]);
    fs::remove_dir_all(e.data().join("SGDK/doc")).unwrap();
    e.run(&["doc"]);
    write_exec(&e.root.join("bin/doxygen"), "#!/bin/sh\n");
    e.run(&["doc"]);
    e.check("pass_through_commands");
}

#[test]
fn uninstall() {
    let mut e = Env::new();
    e.run(&["install"]);
    e.run(&["install", "sgdk", "master-aaaa"]);
    write(&e.data().join("mine.txt"), "keep me");
    write(&e.data().join(".sgdkx-tmp/x"), "");
    e.run(&["uninstall"]);
    e.run(&["uninstall", "-y"]);
    e.tree(&e.data());
    fs::remove_file(e.data().join("mine.txt")).unwrap();
    fs::remove_dir_all(e.data().join(".sgdkx-tmp")).unwrap();
    e.run(&["install", "sgdk", "master-aaaa"]);
    e.run(&["uninstall", "--yes"]);
    e.say(&format!("data exists: {}", e.data().exists()));

    // without $SGDKX_DATA_DIR: ~/.sgdkx/data goes as a whole
    e.home_data = true;
    e.run(&["uninstall", "--yes"]);
    e.run(&["install", "sgdk", "master-aaaa"]);
    write(&e.data().join("mine.txt"), "goes too");
    e.run(&["versions"]);
    e.run(&["uninstall", "--yes"]);
    e.tree(&e.root.join("home"));
    e.requests();
    e.check("uninstall");
}
