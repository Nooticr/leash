//! The tools a build needs, fetched by the engine when the machine has
//! none: CMake, Ninja, and a C and C++ compiler (Zig's, which is clang with
//! everything it needs beside it).
//!
//! Each is one archive, the same the Python world installs with `pip`
//! (PyPI holds them for every system), of a version and a checksum written
//! here: what is run is what was named, or nothing is. They are kept under
//! the servers' folder (`tools/`), beside what they build.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A tool, and its archive for each system.
pub struct Tool {
    pub name: &'static str,
    pub version: &'static str,
    /// Where its program is in the archive, without `.exe`.
    pub program: &'static str,
    pub packages: &'static [Package],
}

pub struct Package {
    pub os: &'static str,
    pub arch: &'static str,
    /// `gnu` or `musl` on Linux where the archive depends on it.
    pub libc: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

pub const CMAKE: Tool = Tool {
    name: "cmake",
    version: "4.5.1",
    program: "cmake/data/bin/cmake",
    packages: &[
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "gnu",
            file: "cmake-4.5.1-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/5c/ca/22ec0453672516eea31f2fc245505b7aef435e5b4b9d76a08b846fafc0c9/cmake-4.5.1-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            sha256: "05f9049726eea26e73392069898c454035e0e27b81a0b17bbaab92250e38fe08",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "gnu",
            file: "cmake-4.5.1-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/63/6d/7c9298fa4b74dc9a05103deec32507a14c3435842a3f025b3178440069b3/cmake-4.5.1-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
            sha256: "6254189b778313382cc47450733602c4d9865e618a643a675277ac94f62fc300",
        },
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "musl",
            file: "cmake-4.5.1-py3-none-musllinux_1_2_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/03/a3/cdd8e03fc0393e274607f082d542a1f9811be8b880cab4e3df9313e78e55/cmake-4.5.1-py3-none-musllinux_1_2_x86_64.whl",
            sha256: "fd34cff601237196e9354adec94db05db73cecb4a0edd6d0574b58361e3b75c5",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "musl",
            file: "cmake-4.5.1-py3-none-musllinux_1_2_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/b6/72/67202f8458c2905c8c3dd0a1b07fa42d350f35f96614b4ef0c2e199eeea5/cmake-4.5.1-py3-none-musllinux_1_2_aarch64.whl",
            sha256: "01854c444de79634a0d7fc98d70fb6a06a9d42bee316efb09623fe35f2b9fa83",
        },
        Package {
            os: "macos",
            arch: "x86_64",
            libc: "",
            file: "cmake-4.5.1-py3-none-macosx_10_10_universal2.whl",
            url: "https://files.pythonhosted.org/packages/f2/d5/aff5921cd3d6aaedac40498690de967c324445c031084f4f0f3bd7acfc77/cmake-4.5.1-py3-none-macosx_10_10_universal2.whl",
            sha256: "0186dbbe478778bf84be5285ae3ed7efdf16cd7956aa10b150b52d3d3846c853",
        },
        Package {
            os: "macos",
            arch: "aarch64",
            libc: "",
            file: "cmake-4.5.1-py3-none-macosx_10_10_universal2.whl",
            url: "https://files.pythonhosted.org/packages/f2/d5/aff5921cd3d6aaedac40498690de967c324445c031084f4f0f3bd7acfc77/cmake-4.5.1-py3-none-macosx_10_10_universal2.whl",
            sha256: "0186dbbe478778bf84be5285ae3ed7efdf16cd7956aa10b150b52d3d3846c853",
        },
        Package {
            os: "windows",
            arch: "x86_64",
            libc: "",
            file: "cmake-4.5.1-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/fc/a1/d8c4cfbf1a484915cdc4019597754e69d2a7a7d0d2397a9f1543f279decc/cmake-4.5.1-py3-none-win_amd64.whl",
            sha256: "0ed06e4d5cee956328663a33ad6b76f0ec36a8df611dba8b212c282776263fdb",
        },
        Package {
            os: "windows",
            arch: "aarch64",
            libc: "",
            file: "cmake-4.5.1-py3-none-win_arm64.whl",
            url: "https://files.pythonhosted.org/packages/10/47/c088aa47a4c1e2521328b1db1a2c66746f7fbe923335459b4feab6e50e8c/cmake-4.5.1-py3-none-win_arm64.whl",
            sha256: "55ab6f654bf2c1f2606ff63c4d8bb2a9dfd1e8a02e584beef3dfb5378b5e1d48",
        },
    ],
};

pub const NINJA: Tool = Tool {
    name: "ninja",
    version: "1.13.2",
    program: "ninja-1.13.2.data/scripts/ninja",
    packages: &[
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "gnu",
            file: "ninja-1.13.2-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/6e/53/ebfed7b689c338dd8ebeec9c0730c8d56821292f14e2536e5f3ef1a05744/ninja-1.13.2-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            sha256: "65a24341b5ac09fcadcc37082660be40a94174e51a937fabf6e2cae26225fa2c",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "gnu",
            file: "ninja-1.13.2-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/35/54/7368ce188625e39acc03ee362bb86cc9bfa6ad15e25c50889ae36e2889b3/ninja-1.13.2-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
            sha256: "d775a5e43e9088f507a6250d57fcf5678eb31268c545feb5064ffeee33735622",
        },
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "musl",
            file: "ninja-1.13.2-py3-none-musllinux_1_2_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/f5/5f/c511f2952f94ab2966d60edd9c34e744ea32f2724b1184b62270bde55b3a/ninja-1.13.2-py3-none-musllinux_1_2_x86_64.whl",
            sha256: "915bd482c4be41c75120fd67a22e0bb3f0fbb3bbc5f95b89787deadd59e27ef2",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "musl",
            file: "ninja-1.13.2-py3-none-musllinux_1_2_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/4d/70/d59fa4261f5ce586f43d8716de1da33d813afc116f0bf9173bf4cdbfdb2a/ninja-1.13.2-py3-none-musllinux_1_2_aarch64.whl",
            sha256: "0e083700470c02ca154a855ae6d692d03564f5064cae52e113896f9ccc078418",
        },
        Package {
            os: "macos",
            arch: "x86_64",
            libc: "",
            file: "ninja-1.13.2-py3-none-macosx_10_9_universal2.whl",
            url: "https://files.pythonhosted.org/packages/b5/b8/90a9518f2264637084d6199bc20c2f3fb97fefc4c474d277720150c3bd6d/ninja-1.13.2-py3-none-macosx_10_9_universal2.whl",
            sha256: "fd82e26c0706ad4ab88e5fdd26f3fab0a987a90f810160f6c322e752c6af298b",
        },
        Package {
            os: "macos",
            arch: "aarch64",
            libc: "",
            file: "ninja-1.13.2-py3-none-macosx_10_9_universal2.whl",
            url: "https://files.pythonhosted.org/packages/b5/b8/90a9518f2264637084d6199bc20c2f3fb97fefc4c474d277720150c3bd6d/ninja-1.13.2-py3-none-macosx_10_9_universal2.whl",
            sha256: "fd82e26c0706ad4ab88e5fdd26f3fab0a987a90f810160f6c322e752c6af298b",
        },
        Package {
            os: "windows",
            arch: "x86_64",
            libc: "",
            file: "ninja-1.13.2-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/3f/dd/3766b5f4d32e8a9b97d195496b0b01fbbe2e1a41669dab0cd6492a6ce199/ninja-1.13.2-py3-none-win_amd64.whl",
            sha256: "1293f4078278b70d0ee4b6cc8f3a9e030656c9b2f59909970343c4fe76070118",
        },
        Package {
            os: "windows",
            arch: "aarch64",
            libc: "",
            file: "ninja-1.13.2-py3-none-win_arm64.whl",
            url: "https://files.pythonhosted.org/packages/b7/8d/59a31fa508070d042571d9d226b541a21000756817313f397da22287ad34/ninja-1.13.2-py3-none-win_arm64.whl",
            sha256: "1db9852e528efa7702f5123969f86678663e46d57ff28ab13f5fd84d64a85fb1",
        },
    ],
};

pub const ZIG: Tool = Tool {
    name: "zig",
    version: "0.17.1",
    program: "ziglang/zig",
    packages: &[
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "gnu",
            file: "ziglang-0.17.1-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/59/e3/2a34676370a11c36b7cd04ffb2439c1089c0530cf4b01408c77cf7f8d9c3/ziglang-0.17.1-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl",
            sha256: "ea6cc5d87b033cf0aedfbc8f9549a908cae6c50ac31f1698188fa48a74524b54",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "gnu",
            file: "ziglang-0.17.1-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/91/72/bb7c4f098ba3e535fa2ebefd9f26327ba63fb0672562959255cb5dd37aff/ziglang-0.17.1-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64.whl",
            sha256: "b7c5f02fccd40f89b999ee16a1f5ddced56e6182370f8affe494bcf8a28cf07e",
        },
        Package {
            os: "linux",
            arch: "x86_64",
            libc: "musl",
            file: "ziglang-0.17.1-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/59/e3/2a34676370a11c36b7cd04ffb2439c1089c0530cf4b01408c77cf7f8d9c3/ziglang-0.17.1-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl",
            sha256: "ea6cc5d87b033cf0aedfbc8f9549a908cae6c50ac31f1698188fa48a74524b54",
        },
        Package {
            os: "linux",
            arch: "aarch64",
            libc: "musl",
            file: "ziglang-0.17.1-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64.whl",
            url: "https://files.pythonhosted.org/packages/91/72/bb7c4f098ba3e535fa2ebefd9f26327ba63fb0672562959255cb5dd37aff/ziglang-0.17.1-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64.whl",
            sha256: "b7c5f02fccd40f89b999ee16a1f5ddced56e6182370f8affe494bcf8a28cf07e",
        },
        Package {
            os: "macos",
            arch: "x86_64",
            libc: "",
            file: "ziglang-0.17.1-py3-none-macosx_13_0_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/17/f6/f4dfc8cf0e510980fda251a8edf99823b9446f5d7a2a6a24801e55e09c28/ziglang-0.17.1-py3-none-macosx_13_0_x86_64.whl",
            sha256: "4e0b4b9c02b8d0d220e9948010f860b62ff11d96abb39762eca5fa2ef3f7bc97",
        },
        Package {
            os: "macos",
            arch: "aarch64",
            libc: "",
            file: "ziglang-0.17.1-py3-none-macosx_13_0_arm64.whl",
            url: "https://files.pythonhosted.org/packages/ea/e1/4a9a97324fcf2d292c14a2e0121ea0df86c01d0c307ea24fa35aebaccd15/ziglang-0.17.1-py3-none-macosx_13_0_arm64.whl",
            sha256: "09953b6af7f64168b915180a42774f520f92d86ef6331b28e33915c7e1f0bb23",
        },
        Package {
            os: "windows",
            arch: "x86_64",
            libc: "",
            file: "ziglang-0.17.1-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/c8/6c/2013114fa780f0cf490cdc98bdd5bf7dce706a5dbd86e50ec4132cf7d4b1/ziglang-0.17.1-py3-none-win_amd64.whl",
            sha256: "69c3dfc3aff6a297ec4017aa904782c0e450eb988982d7f675d83edce27526fb",
        },
        Package {
            os: "windows",
            arch: "aarch64",
            libc: "",
            file: "ziglang-0.17.1-py3-none-win_arm64.whl",
            url: "https://files.pythonhosted.org/packages/70/34/a1d775ceaf325b08c3aca909865e057919d0fe1355e2b59081500ef230a1/ziglang-0.17.1-py3-none-win_arm64.whl",
            sha256: "27a8da5f8eaa0e76ebbc7c2594130ed4646c1101ada2ce0aa86fe580c74154b9",
        },
    ],
};

/// This machine, as the archives name it.
pub fn platform() -> (&'static str, &'static str, &'static str) {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let libc = if os != "linux" {
        ""
    } else if is_musl() {
        "musl"
    } else {
        "gnu"
    };
    (os, arch, libc)
}

/// Whether this Linux speaks musl (Alpine) and not glibc.
fn is_musl() -> bool {
    cfg!(target_env = "musl")
        || std::fs::read_dir("/lib").is_ok_and(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("ld-musl-"))
        }) && !Path::new("/lib/x86_64-linux-gnu").exists()
            && !Path::new("/lib/aarch64-linux-gnu").exists()
            && !Path::new("/lib64/ld-linux-x86-64.so.2").exists()
}

impl Tool {
    /// The archive of this tool for this machine, if there is one.
    pub fn package(&self) -> Option<&'static Package> {
        let (os, arch, libc) = platform();
        self.packages
            .iter()
            .find(|p| p.os == os && p.arch == arch && (p.libc.is_empty() || p.libc == libc))
            // Zig's archive is one for both kinds of Linux.
            .or_else(|| {
                self.packages
                    .iter()
                    .find(|p| p.os == os && p.arch == arch && self.name == "zig")
            })
    }

    fn folder(&self, home: &Path) -> PathBuf {
        home.join("tools")
            .join(format!("{}-{}", self.name, self.version))
    }

    /// Its program under `home`, whether fetched yet or not.
    pub fn path(&self, home: &Path) -> PathBuf {
        let mut p = self.folder(home);
        for part in self.program.split('/') {
            p.push(part);
        }
        if cfg!(windows) {
            p.set_extension("exe");
        }
        p
    }

    /// Its program, if it was fetched earlier.
    pub fn fetched(&self, home: &Path) -> Option<PathBuf> {
        let p = self.path(home);
        (self.folder(home).join(".whole").is_file() && p.is_file()).then_some(p)
    }

    /// Its program: fetched earlier, or fetched now.
    pub fn get(&self, home: &Path) -> Result<PathBuf, String> {
        if let Some(p) = self.fetched(home) {
            return Ok(p);
        }
        let (os, arch, _) = platform();
        let package = self.package().ok_or(format!(
            "there is no {} the engine can fetch for this machine ({os}, {arch})",
            self.name
        ))?;
        fetch(self, package, home)
    }
}

/// Where an archive is fetched from: where PyPI keeps it, or a mirror that
/// holds the same files by name (`LEASH_TOOLS_URL`).
fn address(package: &Package) -> String {
    match std::env::var("LEASH_TOOLS_URL") {
        Ok(base) if !base.is_empty() => {
            format!("{}/{}", base.trim_end_matches('/'), package.file)
        }
        _ => package.url.to_string(),
    }
}

/// A file fetched whole, its checksum computed as it comes. A line now and
/// then says how far it is: an archive can be a hundred megabytes.
pub fn download(url: &str, to: &Path, what: &str) -> Result<String, String> {
    let local = crate::net::is_local(url);
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(!local)
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build();
    let r = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("fetching {what}: {url} answered {code}"),
        other => format!("fetching {what}: {url} could not be reached: {other}"),
    })?;
    let expected: Option<u64> = r.header("content-length").and_then(|v| v.parse().ok());
    let mut reader = r.into_reader();
    let mut out = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let (mut got, mut told) = (0u64, Instant::now());
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("fetching {what}: {e}"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("{}: {e}", to.display()))?;
        got += n as u64;
        if told.elapsed() >= Duration::from_secs(15) {
            told = Instant::now();
            match expected {
                Some(all) if all > 0 => eprintln!(
                    "leash: fetching {what}: {} of {} MB",
                    got / 1_000_000,
                    all / 1_000_000
                ),
                _ => eprintln!("leash: fetching {what}: {} MB", got / 1_000_000),
            }
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    if expected.is_some_and(|all| all != got) {
        return Err(format!(
            "fetching {what}: {got} bytes came, {} were announced",
            expected.unwrap_or(0)
        ));
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A zip archive laid out under a folder, programs still programs. A name
/// that would leave the folder is refused.
pub fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", archive.display()))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = entry.enclosed_name() else {
            return Err(format!(
                "{}: `{}` would be written outside its folder",
                archive.display(),
                entry.name().map(|n| n.to_string()).unwrap_or_default()
            ));
        };
        let path = into.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut out =
            std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("{}: {e}", path.display()))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode & 0o755));
        }
    }
    Ok(())
}

/// One tool fetched, checked against its checksum, and laid out. Put in
/// place whole: a run that looks while it is written finds none.
pub fn fetch(tool: &Tool, package: &Package, home: &Path) -> Result<PathBuf, String> {
    let tools = home.join("tools");
    std::fs::create_dir_all(&tools).map_err(|e| format!("{}: {e}", tools.display()))?;
    let what = format!("{} {}", tool.name, tool.version);
    let url = address(package);
    eprintln!("leash: fetching {what} for the build ({url}), once");
    let archive = tools.join(format!("{}.part-{}", package.file, std::process::id()));
    let sum = download(&url, &archive, &what);
    let sum = match sum {
        Ok(s) => s,
        Err(why) => {
            let _ = std::fs::remove_file(&archive);
            return Err(why);
        }
    };
    if sum != package.sha256 {
        let _ = std::fs::remove_file(&archive);
        return Err(format!(
            "{what} from {url} is not the file the engine knows: its checksum is {sum}, not {}. Nothing of it was kept or run",
            package.sha256
        ));
    }
    let part = tools.join(format!(
        "{}-{}.part-{}",
        tool.name,
        tool.version,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&part);
    let laid = unzip(&archive, &part);
    let _ = std::fs::remove_file(&archive);
    if let Err(why) = laid {
        let _ = std::fs::remove_dir_all(&part);
        return Err(why);
    }
    std::fs::write(part.join(".whole"), format!("{url}\n{sum}\n")).map_err(|e| e.to_string())?;
    let folder = tool.folder(home);
    if std::fs::rename(&part, &folder).is_err() {
        // Another run put it there first: theirs is as good.
        let _ = std::fs::remove_dir_all(&part);
    }
    tool.fetched(home).ok_or(format!(
        "{what} was fetched, and `{}` is not in it",
        tool.program
    ))
}
