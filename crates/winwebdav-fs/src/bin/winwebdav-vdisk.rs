//! winwebdav-vdisk：WinFsp 虚拟盘独立验证入口（t3/t4 自测，不随产品安装包分发）；原型支持写入但限制见 vfs::MAX_BUFFER_BYTES。
//! 密码只能来自命名环境变量或标准输入；不进入 argv、stdout、stderr 或 Debug 输出。
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use winwebdav_fs::{DiskDrive, FsError, FsErrorKind, VirtualDiskManager, VirtualDiskOptions};

static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod console {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    unsafe extern "system" fn handler(event: u32) -> i32 {
        // CTRL_C、CTRL_BREAK、CTRL_CLOSE、CTRL_LOGOFF、CTRL_SHUTDOWN：只置位，由主线程执行安全卸载。
        if matches!(event, 0 | 1 | 2 | 5 | 6) {
            super::STOP.store(true, std::sync::atomic::Ordering::SeqCst);
            1
        } else {
            0
        }
    }
    pub fn install() -> bool {
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1) != 0 && SetConsoleCtrlHandler(None, 1) != 0
        }
    }
    pub fn uninstall() -> bool {
        unsafe { SetConsoleCtrlHandler(Some(handler), 0) != 0 }
    }
}

const DEFAULT_USERNAME_ENV: &str = "WINWEBDAV_DAV_USER";
const DEFAULT_PASSWORD_ENV: &str = "WINWEBDAV_DAV_PASSWORD";

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: String,
    username: Option<String>,
    username_env: String,
    drive: DiskDrive,
    password_env: Option<String>,
    password_stdin: bool,
    allow_http: bool,
}

enum Parsed {
    Run(Args),
    Help,
    Version,
}

fn usage_text() -> &'static str {
    "用法：winwebdav-vdisk mount <URL> --drive <LETTER> [--username <NAME> | --username-env <VAR>] [--password-env <VAR> | --password-stdin] [--allow-http]\n\
\n\
WinFsp 虚拟盘原型独立验证入口（常驻前台；写路径为有界整文件镜像）。\n\
  URL                      WebDAV 根地址，例如 https://webdav.123pan.cn/webdav/\n\
  --drive <LETTER>         指定 D 到 Z 的空闲盘符（V 或 V:）\n\
  --username <NAME>        指定账号（不推荐：会出现在进程参数中）\n\
  --username-env <VAR>     从环境变量读取账号（默认 WINWEBDAV_DAV_USER）\n\
  --password-env <VAR>     从环境变量读取密码（未指定 --password-stdin 时默认 WINWEBDAV_DAV_PASSWORD）\n\
  --password-stdin         从标准输入首行读取密码（不回显、不打日志）\n\
  --allow-http             显式允许明文 HTTP（默认仅 HTTPS）\n\
  -h, --help               显示此帮助\n\
  --version                显示版本\n\
\n\
成功：stdout 输出 MOUNTED<TAB><盘符><TAB><URL> 后保持常驻；Ctrl+C/Ctrl+Break/控制台关闭会尽力安全卸载并以 0 退出。\n\
失败：stderr 输出 ERROR<TAB><KIND><TAB><中文说明>；运行时错误退出 1，用法错误退出 2。\n"
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Parsed, String> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Err("缺少子命令 mount".to_owned());
    };
    match first.as_str() {
        "-h" | "--help" => return Ok(Parsed::Help),
        "--version" => return Ok(Parsed::Version),
        "mount" => {}
        _ => return Err("仅支持子命令 mount；使用 --help 查看用法".to_owned()),
    }
    let rest: Vec<String> = args.collect();
    let mut url: Option<String> = None;
    let mut username: Option<String> = None;
    let mut username_env: Option<String> = None;
    let mut drive: Option<DiskDrive> = None;
    let mut password_env: Option<String> = None;
    let mut password_stdin = false;
    let mut allow_http = false;
    let mut i = 0;
    while i < rest.len() {
        let arg = &rest[i];
        let mut take_value = |name: &str| -> Result<String, String> {
            i += 1;
            rest.get(i)
                .cloned()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("{name} 缺少参数值"))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--allow-http" => allow_http = true,
            "--password-stdin" => password_stdin = true,
            "--username" => {
                if username.is_some() {
                    return Err("--username 只能指定一次".to_owned());
                }
                username = Some(take_value("--username")?);
            }
            "--username-env" => {
                if username_env.is_some() {
                    return Err("--username-env 只能指定一次".to_owned());
                }
                username_env = Some(take_value("--username-env")?);
            }
            "--drive" => {
                if drive.is_some() {
                    return Err("--drive 只能指定一次".to_owned());
                }
                let value = take_value("--drive")?;
                drive = Some(DiskDrive::parse(&value).map_err(|e| e.message)?);
            }
            "--password-env" => {
                if password_env.is_some() {
                    return Err("--password-env 只能指定一次".to_owned());
                }
                password_env = Some(take_value("--password-env")?);
            }
            flag if flag.starts_with('-') => return Err(format!("未知选项：{flag}")),
            positional => {
                if url.is_some() {
                    return Err("只能提供一个 URL 位置参数".to_owned());
                }
                url = Some(positional.to_owned());
            }
        }
        i += 1;
    }
    if username.is_some() && username_env.is_some() {
        return Err("--username 与 --username-env 不能同时使用".to_owned());
    }
    if password_stdin && password_env.is_some() {
        return Err("--password-stdin 与 --password-env 不能同时使用".to_owned());
    }
    Ok(Parsed::Run(Args {
        url: url.ok_or_else(|| "缺少 URL".to_owned())?,
        username,
        username_env: username_env.unwrap_or_else(|| DEFAULT_USERNAME_ENV.to_owned()),
        drive: drive.ok_or_else(|| "缺少 --drive".to_owned())?,
        password_env,
        password_stdin,
        allow_http,
    }))
}

fn read_credential_from_env(name: &str, label: &str) -> Result<String, FsError> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(FsError::new(
            FsErrorKind::InvalidCredentials,
            format!("缺少环境变量 {name} 提供的 WebDAV {label}"),
        )),
    }
}

fn read_password(args: &Args) -> Result<String, FsError> {
    if args.password_stdin {
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|_| FsError::new(FsErrorKind::InvalidCredentials, "无法从标准输入读取密码"))?;
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        if line.is_empty() {
            return Err(FsError::new(
                FsErrorKind::InvalidCredentials,
                "标准输入未提供 WebDAV 密码",
            ));
        }
        Ok(line)
    } else {
        read_credential_from_env(
            args.password_env.as_deref().unwrap_or(DEFAULT_PASSWORD_ENV),
            "密码",
        )
    }
}

fn wipe(value: &mut String) {
    // 仅用于不再需要的秘密缓冲；写入合法的 ASCII NUL 字节后清空长度。
    unsafe { value.as_bytes_mut().fill(0) };
    value.clear();
}

fn report_error(error: &FsError) -> ExitCode {
    eprintln!("ERROR\t{}\t{}", error.kind.as_str(), error.message);
    ExitCode::from(1)
}

fn run() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Help) => {
            print!("{}", usage_text());
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("winwebdav-vdisk {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Run(args)) => args,
        Err(message) => {
            eprintln!("ERROR\tInvalidArguments\t{message}");
            eprintln!("使用 winwebdav-vdisk --help 查看用法");
            return ExitCode::from(2);
        }
    };
    let username = match &args.username {
        Some(value) if !value.is_empty() => value.clone(),
        Some(_) => {
            return report_error(&FsError::new(
                FsErrorKind::InvalidCredentials,
                "WebDAV 账号不能为空",
            ))
        }
        None => match read_credential_from_env(&args.username_env, "账号") {
            Ok(value) => value,
            Err(error) => return report_error(&error),
        },
    };
    let mut password = match read_password(&args) {
        Ok(value) => value,
        Err(error) => return report_error(&error),
    };
    let options = VirtualDiskOptions {
        url: args.url,
        username,
        drive: Some(args.drive),
        allow_http: args.allow_http,
    };
    let manager = VirtualDiskManager::new();
    let mounted = match manager.mount(&options, &password) {
        Ok(info) => info,
        Err(error) => {
            wipe(&mut password);
            return report_error(&error);
        }
    };
    wipe(&mut password);
    if !console::install() {
        let unmount = manager.unmount(mounted.drive);
        return match unmount {
            Ok(_) => report_error(&FsError::new(
                FsErrorKind::Internal,
                "无法安装控制台退出处理器；已安全卸载",
            )),
            Err(error) => report_error(&error),
        };
    }
    // 只输出非敏感挂载信息。URL 已由管理器校验不含内嵌账号/密码；不输出容量来猜测未知值。
    println!("MOUNTED\t{}\t{}", mounted.drive, mounted.url);
    let _ = io::stdout().flush();
    STOP.store(false, Ordering::SeqCst);
    while !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = console::uninstall();
    match manager.unmount(mounted.drive) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => report_error(&error),
    }
}

fn main() -> ExitCode {
    run()
}

// 保留给集成测试直接复用命令行解析，不触及任何真实凭据。
#[allow(dead_code)]
fn _parse_for_tests(args: &[&str]) -> Result<Parsed, String> {
    parse_args(args.iter().map(|s| (*s).to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_without_password_in_argv() {
        let parsed = _parse_for_tests(&[
            "mount",
            "https://dav.example/webdav/",
            "--username",
            "u",
            "--drive",
            "V",
            "--password-stdin",
        ])
        .unwrap();
        let Parsed::Run(args) = parsed else {
            panic!("expected run")
        };
        assert_eq!(args.username.as_deref(), Some("u"));
        assert_eq!(args.drive.to_string(), "V:");
        assert!(args.password_stdin);
        assert!(!args.allow_http);
        assert!(!format!("{args:?}").to_lowercase().contains("password:"));
    }

    #[test]
    fn cli_rejects_bad_drive_and_conflicting_password_sources() {
        assert!(_parse_for_tests(&[
            "mount",
            "https://dav.example/x/",
            "--drive",
            "C:",
            "--password-env",
            "X"
        ])
        .is_err());
        assert!(_parse_for_tests(&[
            "mount",
            "https://dav.example/x/",
            "--drive",
            "V",
            "--password-stdin",
            "--password-env",
            "X"
        ])
        .is_err());
        assert!(_parse_for_tests(&[
            "mount",
            "https://dav.example/x/",
            "--drive",
            "V",
            "--username",
            "u",
            "--username-env",
            "X"
        ])
        .is_err());
        assert!(matches!(
            _parse_for_tests(&["--help"]).unwrap(),
            Parsed::Help
        ));
        assert!(matches!(
            _parse_for_tests(&["--version"]).unwrap(),
            Parsed::Version
        ));
    }

    #[test]
    fn default_sources_are_environment_only() {
        let Parsed::Run(args) = _parse_for_tests(&[
            "mount",
            "http://127.0.0.1:9/dav/",
            "--drive",
            "W",
            "--allow-http",
        ])
        .unwrap() else {
            panic!()
        };
        assert_eq!(args.username_env, "WINWEBDAV_DAV_USER");
        assert!(args.password_env.is_none() && !args.password_stdin);
        assert!(args.allow_http);
        assert_eq!(DEFAULT_PASSWORD_ENV, "WINWEBDAV_DAV_PASSWORD");
    }
}
