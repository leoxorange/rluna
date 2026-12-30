//! Compilation targets: an instruction set, an executable format and the
//! operating system layer of the runtime.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// x86-64 code in a PE `.exe`, importing from kernel32.dll.
    WindowsX64,
    /// AArch64 code in a signed Mach-O executable, importing from libSystem.
    MacosArm64,
    /// System V AMD64 in an ELF PIE, importing from glibc.
    LinuxX64,
}

/// A library can use a platform ABI without needing the process runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryTarget {
    Native(Target),
}

impl LibraryTarget {
    /// Compatibility with callers that used the library-only target.
    #[allow(non_upper_case_globals)]
    pub const LinuxX64: Self = Self::Native(Target::LinuxX64);

    pub fn extension(self) -> &'static str {
        match self {
            Self::Native(Target::WindowsX64) => "dll",
            Self::Native(Target::MacosArm64) => "dylib",
            Self::Native(Target::LinuxX64) => "so",
        }
    }
}

impl Target {
    pub const ALL: [Target; 3] = [Target::WindowsX64, Target::MacosArm64, Target::LinuxX64];

    /// The target matching the machine the compiler runs on, if supported.
    pub fn host() -> Option<Target> {
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Target::WindowsX64)
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Target::MacosArm64)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            Some(Target::LinuxX64)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Target::WindowsX64 => "windows-x64",
            Target::MacosArm64 => "macos-arm64",
            Target::LinuxX64 => "linux-x64",
        }
    }

    pub fn from_name(name: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.name() == name)
    }

    /// File extension of executables, without the dot (may be empty).
    pub fn exe_extension(self) -> &'static str {
        match self {
            Target::WindowsX64 => "exe",
            Target::MacosArm64 | Target::LinuxX64 => "",
        }
    }

    /// Whether programs for this target can open windows (`std/gui.luna`):
    /// its OS layer gives the functions `runtime/gui.lir` asks for (Win32
    /// and GDI on Windows, AppKit, Metal and CoreText on macOS). A target
    /// without them would stop such a program with a `GuiError`.
    pub fn gui(self) -> bool {
        match self {
            Target::WindowsX64 | Target::MacosArm64 => true,
            Target::LinuxX64 => false,
        }
    }

    /// The operating system layer of the runtime (see `runtime/core.lir`).
    pub fn runtime_os_lir(self) -> &'static str {
        match self {
            Target::WindowsX64 => include_str!("runtime/windows.lir"),
            Target::LinuxX64 => include_str!("runtime/linux.lir"),
            Target::MacosArm64 => include_str!("runtime/macos.lir"),
        }
    }
}

/// The host target, or Windows x64 on machines no target runs on.
impl Default for Target {
    fn default() -> Target {
        Target::host().unwrap_or(Target::WindowsX64)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
