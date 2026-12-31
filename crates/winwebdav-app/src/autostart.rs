//! 开机自启（仅 HKCU Run）与启动参数 --minimized-to-tray。
//!
//! 注册表契约（ADR-0003 §9.3）：仅读写
//! HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run 下名为 WinWebDAV 的 REG_SZ 值，
//! 数据为当前 WinWebDAV.exe 的带双引号绝对路径 + 一个空格 + --minimized-to-tray。
//! 不写 HKLM、不创建计划任务/服务/启动文件夹，不触碰其它 Run 值。
//!
//! 结构：AutostartRegistry 是窄注册表接口；生产唯一实现 RegistryRun 固定在上述 Run 子键。
//! 单测使用内存假实现驱动 AutostartService 的完整状态机；注册表集成测试只访问自建的唯一测试子键
//! 并在结束时删除，不读写当前用户真实 Run。

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};

use crate::util::to_wide;

/// HKCU 下唯一允许生产写入的 Run 子键。
pub const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Run 下唯一允许写入的值名（REG_SZ，大小写精确）。
pub const AUTOSTART_VALUE_NAME: &str = "WinWebDAV";
/// 自启命令行尾部参数；与 --minimized-to-tray 启动参数精确一致。
pub const MINIMIZED_TO_TRAY_ARG: &str = "--minimized-to-tray";

/// 启动显示模式。仅识别精确的 --minimized-to-tray；其它未知参数沿用 v1 忽略行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchMode {
    #[default]
    Normal,
    MinimizedToTray,
}

impl LaunchMode {
    /// 从命令行参数（不含 argv[0]）判定启动模式。
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let flag = OsStr::new(MINIMIZED_TO_TRAY_ARG);
        if args.into_iter().any(|arg| arg.as_ref() == flag) {
            Self::MinimizedToTray
        } else {
            Self::Normal
        }
    }

    /// 结合 ui.json.silent_start（默认关闭）得到最终启动方式：手动启动仅在开启静默时与托盘参数等效；
    /// 显式 --minimized-to-tray（开机自启）不受开关影响始终静默，关闭时手动启动显示主窗口。
    pub fn with_silent_setting(self, silent_start: bool) -> Self {
        match (self, silent_start) {
            (Self::Normal, true) => Self::MinimizedToTray,
            _ => self,
        }
    }
}

/// 形成 Run 值数据的唯一函数：ASCII 双引号包裹 exe 绝对路径，后跟一个空格与精确参数。
pub fn format_run_value(executable: &str) -> String {
    format!("\"{executable}\" {MINIMIZED_TO_TRAY_ARG}")
}

/// 判定已有 Run 数据是否精确等于“当前 exe 带引号绝对路径 + 空格 + --minimized-to-tray”。
///
/// 路径部分按 ASCII 大小写不敏感比较（Windows 路径语义；非 ASCII 字符按原样比较），
/// 空格与参数部分必须逐字符精确；未加引号、相对路径、其它参数、多余空格/尾随字符均不匹配。
pub fn run_value_matches(current_executable: &str, raw_value: &str) -> bool {
    let Some(rest) = raw_value.strip_prefix('"') else {
        return false;
    };
    let Some((path, arguments)) = rest.split_once('"') else {
        return false;
    };
    !path.is_empty()
        && !current_executable.is_empty()
        && path.eq_ignore_ascii_case(current_executable)
        && arguments == format!(" {MINIMIZED_TO_TRAY_ARG}")
}

/// 启动时对 HKCU Run 值的观察结果（用于回显复选框与可选非阻塞提示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    /// 值不存在：未启用，无警告。
    Disabled,
    /// 值存在且与当前 exe + 精确参数匹配：显示已勾选。
    Enabled,
    /// 值存在但指向其它路径/参数或不是 REG_SZ：不冒认，显示未勾选，不自动改写。
    OtherPathOrArgs,
    /// 读取或定位当前 exe 失败（Win32 错误码）：显示未勾选并如实提示。
    ReadFailed(u32),
}

/// 注册表操作失败分类（仅用于脱敏提示，不包含任何注册表数据）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartOperation {
    ResolveExe,
    Read,
    Write,
    Delete,
}

/// 注册表操作错误：操作类别 + Win32 错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutostartError {
    pub operation: AutostartOperation,
    pub code: u32,
}

impl std::fmt::Display for AutostartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let action = match self.operation {
            AutostartOperation::ResolveExe => crate::i18n::t("autostart.action.resolve_exe"),
            AutostartOperation::Read => crate::i18n::t("autostart.action.read"),
            AutostartOperation::Write => crate::i18n::t("autostart.action.write"),
            AutostartOperation::Delete => crate::i18n::t("autostart.action.delete"),
        };
        f.write_str(&crate::i18n::tf(
            "autostart.error",
            &[("action", action), ("code", &self.code.to_string())],
        ))
    }
}

impl std::error::Error for AutostartError {}

fn registry_error(operation: AutostartOperation, code: u32) -> AutostartError {
    AutostartError { operation, code }
}

/// 窄注册表后端：只操作固定的 WinWebDAV 值名；失败返回脱敏错误。
pub trait AutostartRegistry {
    /// 读取原始 REG_SZ 数据；不存在返回 Ok(None)。
    fn read(&self) -> Result<Option<String>, AutostartError>;
    /// 以 REG_SZ 写入/更新完整命令行。
    fn write(&self, command: &str) -> Result<(), AutostartError>;
    /// 删除本应用值；值不存在也成功。
    fn delete(&self) -> Result<(), AutostartError>;
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: self.0 仅由本模块的成功 RegOpenKeyExW/RegCreateKeyExW 产生，且只关闭一次。
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// 真实注册表后端。生产入口固定 HKCU\\...\\Run；测试仅可自建唯一专用子键。
pub struct RegistryRun {
    subkey: String,
}

impl RegistryRun {
    /// 生产唯一入口：HKCU\Software\Microsoft\Windows\CurrentVersion\Run 的 WinWebDAV 值。
    pub fn production() -> Self {
        Self {
            subkey: RUN_SUBKEY.to_owned(),
        }
    }

    #[cfg(test)]
    fn test_subkey(subkey: String) -> Self {
        Self { subkey }
    }

    fn query_inner(&self) -> Result<Option<String>, u32> {
        let subkey = to_wide(&self.subkey);
        let mut raw_key: HKEY = std::ptr::null_mut();
        // SAFETY: subkey 以 NUL 结尾；raw_key 是本栈帧有效输出；仅请求 KEY_QUERY_VALUE。
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut raw_key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        let key = RegKey(raw_key);
        let name = to_wide(AUTOSTART_VALUE_NAME);
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut size: u32 = 0;
        // 第一次只取类型与字节数（lpData 为空是合法用法）。
        // SAFETY: name 以 NUL 结尾；输出指针均指向本栈帧有效变量。
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        if value_type != REG_SZ {
            return Ok(Some(String::new()));
        }
        let units = (size as usize).div_ceil(2).max(1);
        let mut buffer = vec![0u16; units];
        let mut byte_len = (buffer.len() * 2) as u32;
        // SAFETY: buffer 足够容纳 size 字节（向上取整到 u16）；输出长度不超过缓冲容量。
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr().cast::<u8>(),
                &mut byte_len,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        if value_type != REG_SZ {
            return Ok(Some(String::new()));
        }
        let count = ((byte_len as usize) / 2).min(buffer.len());
        let end = buffer[..count]
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(count);
        Ok(Some(String::from_utf16_lossy(&buffer[..end])))
    }

    fn write_inner(&self, command: &str) -> Result<(), u32> {
        let subkey = to_wide(&self.subkey);
        let mut raw_key: HKEY = std::ptr::null_mut();
        let mut disposition: u32 = 0;
        // SAFETY: 指针在调用期间有效；不传安全属性/类名；仅请求 KEY_SET_VALUE。
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut raw_key,
                &mut disposition,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        let key = RegKey(raw_key);
        let name = to_wide(AUTOSTART_VALUE_NAME);
        let data: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = (data.len() * 2) as u32;
        // SAFETY: name 以 NUL 结尾；data 在调用期间存活且含终止 NUL，字节数与容量一致。
        let status = unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast::<u8>(),
                byte_len,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(status)
        }
    }

    fn delete_inner(&self) -> Result<(), u32> {
        let subkey = to_wide(&self.subkey);
        let mut raw_key: HKEY = std::ptr::null_mut();
        // SAFETY: subkey 以 NUL 结尾；raw_key 为本栈帧有效输出；仅请求 KEY_SET_VALUE。
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut raw_key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        let key = RegKey(raw_key);
        let name = to_wide(AUTOSTART_VALUE_NAME);
        // SAFETY: name 以 NUL 结尾；只删除本应用值名，不触碰其它值。
        let status = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(status)
        }
    }
}

impl AutostartRegistry for RegistryRun {
    fn read(&self) -> Result<Option<String>, AutostartError> {
        self.query_inner()
            .map_err(|code| registry_error(AutostartOperation::Read, code))
    }

    fn write(&self, command: &str) -> Result<(), AutostartError> {
        self.write_inner(command)
            .map_err(|code| registry_error(AutostartOperation::Write, code))
    }

    fn delete(&self) -> Result<(), AutostartError> {
        self.delete_inner()
            .map_err(|code| registry_error(AutostartOperation::Delete, code))
    }
}

/// 用 GetModuleFileNameW 取得当前运行 exe 的完整绝对路径；缓冲区不足时倍增重试到 32768 个 UTF-16。
pub fn current_executable_path() -> Result<PathBuf, u32> {
    let mut buffer = vec![0u16; 260];
    loop {
        // SAFETY: buffer 在调用期间有效可写；nSize 为其 UTF-16 单元数。
        let copied = unsafe {
            GetModuleFileNameW(
                std::ptr::null_mut(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
            )
        };
        if copied == 0 {
            // SAFETY: 仅读取当前线程的 last-error。
            return Err(unsafe { GetLastError() });
        }
        let copied = copied as usize;
        if copied < buffer.len() {
            let path = PathBuf::from(OsString::from_wide(&buffer[..copied]));
            return if path.is_absolute() {
                Ok(path)
            } else {
                Err(123) // ERROR_INVALID_NAME：GetModuleFileNameW 本应总是返回绝对路径。
            };
        }
        if buffer.len() >= 32768 {
            return Err(206); // ERROR_FILENAME_EXCED_RANGE
        }
        let next = (buffer.len() * 2).min(32768);
        buffer.resize(next, 0);
    }
}

/// 一次显式勾选/取消勾选后的结果：包含应恢复到的复选框状态；不做任何隐式重试或自动改写。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartToggleOutcome {
    /// 已写入当前 exe 的精确命令行，复选框保持勾选。
    Enabled,
    /// 已删除本应用值（或值本不存在），复选框保持未勾选。
    Disabled,
    /// 写入失败：恢复未勾选并如实提示，不假装已启用。
    EnableFailed(AutostartError),
    /// 删除失败：保持勾选并如实提示，不假装已关闭。
    DisableFailed(AutostartError),
}

impl AutostartToggleOutcome {
    /// 操作后复选框应显示的状态（失败时恢复到操作前的真实状态）。
    pub fn checkbox_checked(self) -> bool {
        matches!(self, Self::Enabled | Self::DisableFailed(_))
    }
}

/// 开机自启 UI 服务：读取状态与显式切换；后端可注入（单测内存假实现）。
pub struct AutostartService {
    backend: Box<dyn AutostartRegistry>,
    executable: Result<String, u32>,
}

impl AutostartService {
    /// 生产入口：真实 HKCU Run 后端 + GetModuleFileNameW 当前 exe。
    pub fn production() -> Self {
        let executable = current_executable_path().map(|path| path.to_string_lossy().into_owned());
        Self {
            backend: Box::new(RegistryRun::production()),
            executable,
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Box<dyn AutostartRegistry>, executable: Result<String, u32>) -> Self {
        Self {
            backend,
            executable,
        }
    }

    /// 启动时只读观察；绝不写入或修正注册表。
    pub fn observe(&self) -> AutostartState {
        let executable = match &self.executable {
            Ok(path) => path,
            Err(code) => return AutostartState::ReadFailed(*code),
        };
        match self.backend.read() {
            Ok(None) => AutostartState::Disabled,
            Ok(Some(raw)) if run_value_matches(executable, &raw) => AutostartState::Enabled,
            Ok(Some(_)) => AutostartState::OtherPathOrArgs,
            Err(error) => AutostartState::ReadFailed(error.code),
        }
    }

    /// 用户显式切换复选框：勾选则写入/更新，取消则删除；返回真实结果与回显状态。
    pub fn set_enabled(&self, desired_checked: bool) -> AutostartToggleOutcome {
        if desired_checked {
            let executable = match &self.executable {
                Ok(path) => path,
                Err(code) => {
                    return AutostartToggleOutcome::EnableFailed(AutostartError {
                        operation: AutostartOperation::ResolveExe,
                        code: *code,
                    });
                }
            };
            match self.backend.write(&format_run_value(executable)) {
                Ok(()) => AutostartToggleOutcome::Enabled,
                Err(error) => AutostartToggleOutcome::EnableFailed(error),
            }
        } else {
            match self.backend.delete() {
                Ok(()) => AutostartToggleOutcome::Disabled,
                Err(error) => AutostartToggleOutcome::DisableFailed(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    const EXE: &str = r"C:\Program Files\WinWebDAV\WinWebDAV.exe";

    struct FakeRegistry {
        value: RefCell<Option<String>>,
        writes: Cell<usize>,
        deletes: Cell<usize>,
        fail_read: bool,
        fail_write: bool,
        fail_delete: bool,
    }

    impl FakeRegistry {
        fn new(value: Option<&str>) -> Self {
            Self {
                value: RefCell::new(value.map(str::to_owned)),
                writes: Cell::new(0),
                deletes: Cell::new(0),
                fail_read: false,
                fail_write: false,
                fail_delete: false,
            }
        }
    }

    impl AutostartRegistry for FakeRegistry {
        fn read(&self) -> Result<Option<String>, AutostartError> {
            if self.fail_read {
                Err(AutostartError {
                    operation: AutostartOperation::Read,
                    code: 5,
                })
            } else {
                Ok(self.value.borrow().clone())
            }
        }

        fn write(&self, command: &str) -> Result<(), AutostartError> {
            self.writes.set(self.writes.get() + 1);
            if self.fail_write {
                Err(AutostartError {
                    operation: AutostartOperation::Write,
                    code: 5,
                })
            } else {
                *self.value.borrow_mut() = Some(command.to_owned());
                Ok(())
            }
        }

        fn delete(&self) -> Result<(), AutostartError> {
            self.deletes.set(self.deletes.get() + 1);
            if self.fail_delete {
                Err(AutostartError {
                    operation: AutostartOperation::Delete,
                    code: 5,
                })
            } else {
                *self.value.borrow_mut() = None;
                Ok(())
            }
        }
    }

    #[test]
    fn launch_mode_only_recognizes_exact_flag_and_ignores_unknown_args() {
        let none: [&str; 0] = [];
        assert_eq!(LaunchMode::from_args(none), LaunchMode::Normal);
        assert_eq!(
            LaunchMode::from_args(["foo", "--other"]),
            LaunchMode::Normal
        );
        assert_eq!(
            LaunchMode::from_args(["--MINIMIZED-TO-TRAY"]),
            LaunchMode::Normal
        );
        assert_eq!(
            LaunchMode::from_args(["--minimized-to-tray=1"]),
            LaunchMode::Normal
        );
        assert_eq!(
            LaunchMode::from_args(["x", "--minimized-to-tray"]),
            LaunchMode::MinimizedToTray
        );
        assert_eq!(
            LaunchMode::from_args(["--minimized-to-tray".to_owned()]),
            LaunchMode::MinimizedToTray
        );
        assert_eq!(
            LaunchMode::from_args([
                OsString::from("其它"),
                OsString::from("--minimized-to-tray")
            ]),
            LaunchMode::MinimizedToTray
        );
    }

    #[test]
    fn silent_setting_hides_manual_launch_but_never_makes_boot_flag_visible() {
        // 显式开启：手动启动等同 --minimized-to-tray，直接常驻托盘。
        assert_eq!(
            LaunchMode::Normal.with_silent_setting(true),
            LaunchMode::MinimizedToTray
        );
        // 默认关闭：手动启动显示主窗口。
        assert_eq!(
            LaunchMode::Normal.with_silent_setting(false),
            LaunchMode::Normal
        );
        // 开机自启（显式参数）无论设置如何都静默到托盘。
        assert_eq!(
            LaunchMode::MinimizedToTray.with_silent_setting(true),
            LaunchMode::MinimizedToTray
        );
        assert_eq!(
            LaunchMode::MinimizedToTray.with_silent_setting(false),
            LaunchMode::MinimizedToTray
        );
    }

    #[test]
    fn run_value_format_is_exact_quoted_executable_space_argument() {
        assert_eq!(
            format_run_value(EXE),
            "\"C:\\Program Files\\WinWebDAV\\WinWebDAV.exe\" --minimized-to-tray"
        );
        let unicode = r"D:\应用 数据\WinWebDAV\WinWebDAV.exe";
        let value = format_run_value(unicode);
        assert!(value.starts_with('"') && value.ends_with("\" --minimized-to-tray"));
        assert_eq!(value.matches("--minimized-to-tray").count(), 1);
        assert!(run_value_matches(unicode, &value));
    }

    #[test]
    fn run_value_matches_path_case_insensitively_but_arguments_exactly() {
        let value = format_run_value(EXE);
        assert!(run_value_matches(EXE, &value));
        assert!(run_value_matches(
            r"c:\program files\winwebdav\WINWEBDAV.EXE",
            &value
        ));
        let other_path_same_args = format_run_value(r"C:\Other\WinWebDAV.exe");
        assert!(!run_value_matches(EXE, &other_path_same_args));
        assert!(!run_value_matches(
            EXE,
            &value.replace("--minimized-to-tray", "--MINIMIZED-TO-TRAY")
        ));
        assert!(!run_value_matches(EXE, &format!("{value} --extra")));
        assert!(!run_value_matches(
            EXE,
            &value.replace(" --minimized", "  --minimized")
        ));
        assert!(!run_value_matches(EXE, &format!("{value} ")));
        assert!(!run_value_matches(EXE, value.trim_matches('"')));
        assert!(!run_value_matches(
            EXE,
            &format!("\"{EXE}\" {MINIMIZED_TO_TRAY_ARG}").replace(' ', "\u{3000}")
        ));
        assert!(!run_value_matches(EXE, ""));
        assert!(!run_value_matches("", "\"\" --minimized-to-tray"));
        assert!(!run_value_matches(EXE, EXE));
        assert!(!run_value_matches(
            EXE,
            "\"WinWebDAV.exe\" --minimized-to-tray"
        ));
    }

    #[test]
    fn production_registry_is_pinned_to_current_user_run_only() {
        let run = RegistryRun::production();
        assert_eq!(run.subkey, RUN_SUBKEY);
        assert_eq!(RUN_SUBKEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
        assert_eq!(AUTOSTART_VALUE_NAME, "WinWebDAV");
        assert_eq!(MINIMIZED_TO_TRAY_ARG, "--minimized-to-tray");
        let source = include_str!("autostart.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(!production.contains("HKEY_LOCAL_MACHINE"));
        assert!(!production.contains("HKEY_USERS"));
        assert!(!production.contains("TaskService"));
        assert!(!production.contains("schtasks"));
        assert!(!production.contains("powershell"));
    }

    #[test]
    fn observation_is_read_only_and_default_is_unchecked_without_write() {
        let fake = FakeRegistry::new(None);
        let service =
            AutostartService::with_backend(Box::new(FakeRegistry::new(None)), Ok(EXE.to_owned()));
        assert_eq!(service.observe(), AutostartState::Disabled);
        let _ = fake;
    }

    #[test]
    fn missing_value_observes_disabled_and_never_auto_writes() {
        struct Shared(std::rc::Rc<FakeRegistry>);
        impl AutostartRegistry for Shared {
            fn read(&self) -> Result<Option<String>, AutostartError> {
                self.0.read()
            }
            fn write(&self, command: &str) -> Result<(), AutostartError> {
                self.0.write(command)
            }
            fn delete(&self) -> Result<(), AutostartError> {
                self.0.delete()
            }
        }
        let fake = std::rc::Rc::new(FakeRegistry::new(None));
        let service =
            AutostartService::with_backend(Box::new(Shared(fake.clone())), Ok(EXE.to_owned()));
        assert_eq!(service.observe(), AutostartState::Disabled);
        assert_eq!(service.observe(), AutostartState::Disabled);
        assert_eq!(
            fake.writes.get(),
            0,
            "loading observation must never write Run"
        );
        assert_eq!(fake.deletes.get(), 0);
        assert_eq!(fake.value.borrow().as_deref(), None);
    }

    #[test]
    fn explicit_enable_writes_exact_value_once_and_disable_deletes_it() {
        struct Shared(std::rc::Rc<FakeRegistry>);
        impl AutostartRegistry for Shared {
            fn read(&self) -> Result<Option<String>, AutostartError> {
                self.0.read()
            }
            fn write(&self, command: &str) -> Result<(), AutostartError> {
                self.0.write(command)
            }
            fn delete(&self) -> Result<(), AutostartError> {
                self.0.delete()
            }
        }
        let fake = std::rc::Rc::new(FakeRegistry::new(None));
        let service =
            AutostartService::with_backend(Box::new(Shared(fake.clone())), Ok(EXE.to_owned()));
        let outcome = service.set_enabled(true);
        assert_eq!(outcome, AutostartToggleOutcome::Enabled);
        assert!(outcome.checkbox_checked());
        assert_eq!(fake.writes.get(), 1);
        assert_eq!(
            fake.value.borrow().as_deref(),
            Some("\"C:\\Program Files\\WinWebDAV\\WinWebDAV.exe\" --minimized-to-tray")
        );
        assert_eq!(service.observe(), AutostartState::Enabled);

        let outcome = service.set_enabled(false);
        assert_eq!(outcome, AutostartToggleOutcome::Disabled);
        assert!(!outcome.checkbox_checked());
        assert_eq!(fake.deletes.get(), 1);
        assert_eq!(*fake.value.borrow(), None);
        assert_eq!(service.observe(), AutostartState::Disabled);

        // 取消勾选删除不存在值也成功（幂等）。
        assert_eq!(service.set_enabled(false), AutostartToggleOutcome::Disabled);
        assert_eq!(fake.deletes.get(), 2);
    }

    #[test]
    fn other_path_or_args_is_unchecked_not_rewritten_until_user_checks() {
        let other = "\"D:\\Old\\WinWebDAV.exe\" --minimized-to-tray";
        let fake = std::rc::Rc::new(FakeRegistry::new(Some(other)));
        struct Shared(std::rc::Rc<FakeRegistry>);
        impl AutostartRegistry for Shared {
            fn read(&self) -> Result<Option<String>, AutostartError> {
                self.0.read()
            }
            fn write(&self, command: &str) -> Result<(), AutostartError> {
                self.0.write(command)
            }
            fn delete(&self) -> Result<(), AutostartError> {
                self.0.delete()
            }
        }
        let service =
            AutostartService::with_backend(Box::new(Shared(fake.clone())), Ok(EXE.to_owned()));
        assert_eq!(service.observe(), AutostartState::OtherPathOrArgs);
        assert_eq!(
            fake.writes.get(),
            0,
            "observe must not rewrite other path/args"
        );
        assert_eq!(fake.value.borrow().as_deref(), Some(other));

        assert_eq!(service.set_enabled(true), AutostartToggleOutcome::Enabled);
        assert_eq!(fake.writes.get(), 1);
        assert_eq!(
            fake.value.borrow().as_deref(),
            Some(format_run_value(EXE).as_str())
        );
        assert_eq!(service.observe(), AutostartState::Enabled);
    }

    #[test]
    fn write_failure_reverts_to_unchecked_and_reports_error_without_faking_enabled() {
        let mut fake = FakeRegistry::new(None);
        fake.fail_write = true;
        let service = AutostartService::with_backend(Box::new(fake), Ok(EXE.to_owned()));
        let outcome = service.set_enabled(true);
        assert!(
            matches!(outcome, AutostartToggleOutcome::EnableFailed(error) if error.operation == AutostartOperation::Write && error.code == 5)
        );
        assert!(!outcome.checkbox_checked());
        assert_eq!(service.observe(), AutostartState::Disabled);
    }

    #[test]
    fn delete_failure_keeps_checked_and_reports_error_without_faking_disabled() {
        let value = format_run_value(EXE);
        let mut fake = FakeRegistry::new(Some(&value));
        fake.fail_delete = true;
        let service = AutostartService::with_backend(Box::new(fake), Ok(EXE.to_owned()));
        let outcome = service.set_enabled(false);
        assert!(
            matches!(outcome, AutostartToggleOutcome::DisableFailed(error) if error.operation == AutostartOperation::Delete && error.code == 5)
        );
        assert!(outcome.checkbox_checked());
        assert_eq!(service.observe(), AutostartState::Enabled);
        assert_eq!(service.observe(), AutostartState::Enabled);
    }

    #[test]
    fn read_failure_and_exe_resolution_failure_are_unchecked_and_reported() {
        let mut fake = FakeRegistry::new(None);
        fake.fail_read = true;
        let service = AutostartService::with_backend(Box::new(fake), Ok(EXE.to_owned()));
        assert_eq!(service.observe(), AutostartState::ReadFailed(5));

        let mut fake = FakeRegistry::new(None);
        fake.fail_write = true; // 即使误写也会失败，但路径错误应先返回 ResolveExe。
        let service = AutostartService::with_backend(Box::new(fake), Err(0));
        assert_eq!(service.observe(), AutostartState::ReadFailed(0));
        let outcome = service.set_enabled(true);
        assert_eq!(
            outcome,
            AutostartToggleOutcome::EnableFailed(AutostartError {
                operation: AutostartOperation::ResolveExe,
                code: 0
            })
        );
        assert!(!outcome.checkbox_checked());
    }

    #[test]
    fn autostart_error_display_is_readable_and_never_contains_registry_data() {
        let error = AutostartError {
            operation: AutostartOperation::Write,
            code: 5,
        };
        assert_eq!(error.to_string(), "写入开机自启设置失败（Win32 错误 5）");
        assert_eq!(
            AutostartError {
                operation: AutostartOperation::Delete,
                code: 2
            }
            .to_string(),
            "删除开机自启设置失败（Win32 错误 2）"
        );
        assert_eq!(
            AutostartError {
                operation: AutostartOperation::ResolveExe,
                code: 0
            }
            .to_string(),
            "定位当前程序路径失败（Win32 错误 0）"
        );
    }

    #[test]
    fn current_executable_path_is_absolute_for_test_harness() {
        let path =
            current_executable_path().expect("GetModuleFileNameW should succeed for test process");
        assert!(path.is_absolute());
        assert!(path.is_file(), "test executable should exist: {path:?}");
        assert!(path.to_string_lossy().to_lowercase().ends_with(".exe"));
    }

    #[test]
    fn registry_integration_runs_only_against_private_test_subkey_and_cleans_up() {
        struct TestKeyCleanup(String);
        impl Drop for TestKeyCleanup {
            fn drop(&mut self) {
                let subkey = to_wide(&self.0);
                // SAFETY: 仅删除本测试自建、只含 WINWEBDAV 一个值的唯一子键。
                unsafe {
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, subkey.as_ptr());
                }
            }
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let subkey = format!(
            "Software\\WinWebDAV-t6-selftest-{}-{nanos}",
            std::process::id()
        );
        let _cleanup = TestKeyCleanup(subkey.clone());
        let backend = RegistryRun::test_subkey(subkey.clone());
        assert_eq!(backend.read(), Ok(None), "private test key starts absent");
        let expected = format_run_value(EXE);
        backend.write(&expected).expect("write private test value");
        assert_eq!(backend.read(), Ok(Some(expected.clone())));
        let replacement = format_run_value(r"D:\Unicode 路径\WinWebDAV.exe");
        backend
            .write(&replacement)
            .expect("update private test value");
        assert_eq!(backend.read(), Ok(Some(replacement.clone())));
        backend.delete().expect("delete private test value");
        assert_eq!(backend.read(), Ok(None));
        backend
            .delete()
            .expect("deleting absent private test value is idempotent");
        // 用服务层再走一次显式切换；仅内存中模拟 exe 路径，后端仍是自建私有键。
        let service = AutostartService::with_backend(
            Box::new(RegistryRun::test_subkey(subkey.clone())),
            Ok(EXE.to_owned()),
        );
        assert_eq!(service.observe(), AutostartState::Disabled);
        assert_eq!(service.set_enabled(true), AutostartToggleOutcome::Enabled);
        assert_eq!(service.observe(), AutostartState::Enabled);
        assert_eq!(service.set_enabled(false), AutostartToggleOutcome::Disabled);
        assert_eq!(service.observe(), AutostartState::Disabled);
    }
}
