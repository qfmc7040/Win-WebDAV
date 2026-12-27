//! winwebdav-cli：WinWebDAV 命令行工具（仅经 winwebdav-core 公共 API，不直接调用 WNet/DPAPI/状态文件）。
//!
//! 输出契约见 ADR-0001 §9：stdout 仅成功结果行/帮助/版本；stderr 为警告与单行 ERROR；
//! 退出码 0=成功/帮助/版本，1=核心操作失败，2=用法或输入编码错误。密码只来自 stdin、环境变量或已保存配置。

use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use winwebdav_core::{
    normalize_url, winfsp_availability, CoreError, DriveInfo, DriveLetter, DrivePreference,
    MountMode, MountOutcomeV2, MountRequestV2, PasswordSource, SecretString, ShutdownOutcome,
    WinFspAvailability, WinFspUnavailableReason, WinWebDavService,
};

const HELP_BODY: &str = r#"winwebdav-cli —— WinWebDAV v2 命令行工具（默认应用内 WinFsp 虚拟盘；可显式选择 WebClient 兼容模式）

用法:
  winwebdav-cli --help | -h
  winwebdav-cli --version | -V
  winwebdav-cli list
  winwebdav-cli status
  winwebdav-cli mount <URL> --username <NAME> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
  winwebdav-cli mount --profile <PROFILE_ID> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
  winwebdav-cli unmount <DRIVE>

命令:
  list                    只读列出当前 WNet 网络驱动器（不修改映射或状态文件）。
                          每行输出: <盘符><TAB><managed|external><TAB><远程名>，按盘符升序；无连接则零行。
                          WinFsp 虚拟盘不是 WNet 连接，新进程的 list 看不到其他进程托管的虚拟盘。
  status                  只读摘要：WinFsp 可用性与统一驱动器列表（模式、归属、真实容量文字、远程名）。
                          首行 WINFS<TAB><available|unavailable><TAB><版本或原因>；
                          每盘一行 DRIVE<TAB><盘符><TAB><winfsp|webclient><TAB><managed|external><TAB><display_text><TAB><remote名>。
                          不挂载、不卸载、不写任何状态；WinFsp 不可用也退出 0。
  mount                   挂载 WebDAV。直接模式必须提供 URL 与 --username；
                          配置模式用 --profile 读取已保存的 URL、用户名与盘符偏好。
                          --mode 省略时默认 winfsp（前台常驻）；--mode webclient 为兼容回退（一次性）。
                          HTTPS 为默认推荐协议；http:// 必须显式传 --allow-http。
  unmount <DRIVE>         v2 统一卸载：仅卸载本进程自有 WinFsp 虚拟盘，或归属匹配的 WebClient 托管映射。
                          外部映射（例如其他程序建立的 Z:）与本地卷只读，绝不断开/停止。
                          其他进程托管的 WinFsp 虚拟盘对本进程不可见，返回 NOT_MANAGED；请到托管窗口按 Ctrl+C 或安全退出。
                          成功输出恰一行: UNMOUNTED<TAB><盘符>。
  --help, -h              显示本帮助并退出 0；mount --help 也可显示本帮助并退出 0。
  --version, -V           退出 0：首行为 winwebdav-cli <版本>，其后另起行显示许可与第三方声明（不混入首行版本）。

mount 选项:
  <URL>                   直接模式的位置参数。省略协议时默认 https://；仅允许 http/https 与 ASCII 规范化地址。
  --username <NAME>       直接模式的用户名（去除首尾 ASCII 空白后交给核心校验，可为空密码账号）。
  --profile <PROFILE_ID>  配置模式：使用已保存的非敏感配置；与 URL 位置参数互斥，且不接受 --username。
  --mode <MODE>           挂载方式，仅 mount 接受：winfsp（默认，应用内虚拟盘）或 webclient（Windows WebClient 兼容回退）。
                          大小写精确；其它值/缺值/重复给不同值均为用法错误。模式必须显式，失败绝不自动切换另一模式。
                          --mode winfsp 在前台常驻托管虚拟盘：成功后 stdout 依次输出
                            MOUNTED<TAB><盘符><TAB><规范化URL>
                            MODE<TAB>winfsp
                            CAPACITY<TAB><容量真实文字>
                          然后阻塞等待终止信号；请按 Ctrl+C（或 Ctrl+Break）安全卸载并退出。
                          正常安全卸载后 stdout 追加 UNMOUNTED<TAB><盘符> 并退出 0；卸载失败 stderr 输出 ERROR<TAB>UNMOUNT_FAILED<TAB>… 并退出 1。
                          --mode webclient 保持 v1 一次性行为：成功只输出一行 MOUNTED 并退出 0，映射保留；不打印容量数字。
                          WinFsp 2.2 不可用返回 WINFS_UNAVAILABLE，提示安装 WinFsp 2.2 或显式改用 --mode webclient，绝不静默回退。
  --drive <LETTER>        指定 D: 到 Z: 的盘符（可带冒号，大小写均可）；省略时配置模式沿用配置偏好，
                          直接模式自动从 Z 到 D 选择第一个空闲盘符。盘符占用返回 DRIVE_IN_USE。
  --password-stdin        从标准输入读至 EOF 的 UTF-8 文本作为密码，仅去掉末尾至多一个行结束符（CRLF/LF/CR），
                          其余字符（含空格、Tab、内部换行、非 ASCII）原样保留；EOF 为空表示空密码。
  --password-env <VAR>    读取环境变量 VAR 的 Unicode 值原样作为密码（不裁剪）；未定义或非 Unicode 为用法错误。
  --allow-http            显式允许明文 HTTP。仅当规范化协议为 http 且传入本选项时，在挂载前向 stderr 打印一次:
                          WARNING<TAB>INSECURE_HTTP<TAB><中文风险说明>
                          HTTP 可能泄露用户名、密码与数据，请仅在可信网络使用；仍受 Windows 策略约束。
                          不带本选项的 http 请求返回 INSECURE_HTTP_NOT_ALLOWED，且不调用挂载后端。
                          配置模式下未给 --password-stdin/--password-env 时使用该配置已保存的密码（仅由核心用当前用户
                          DPAPI 解密），没有或身份不一致返回 SAVED_PASSWORD_UNAVAILABLE，不会回退为空密码。

密码来源与安全:
  密码只能来自 --password-stdin、--password-env 或核心已保存的配置（当前用户 DPAPI 密文）。
  CLI 不接受 --password、-p 等明文密码选项，也不把任何位置参数当密码；未知选项报用法错误且不回显其后的值。
  CLI 不创建或修改配置与密文；list 只读；mount 成功后只写托管记录；unmount 更新托管记录。

输出与退出码（脚本稳定接口，UTF-8 + LF，无 ANSI 颜色）:
  0  成功；--help/--version；status 只读完成（即使 WinFsp 不可用）；或 WinFsp 前台收到终止信号并安全卸载完成。
  1  核心操作失败，或 WinFsp 前台安全卸载失败：stderr 输出一行 ERROR<TAB><错误码><TAB><中文说明>
     （例如 INVALID_URL、AUTHENTICATION_FAILED、WINFS_UNAVAILABLE、UNMOUNT_FAILED）；失败时 stdout 为空
     （前台模式已输出 MOUNTED 等行后收到信号，若卸载失败仅在 stderr 追加 ERROR<TAB>UNMOUNT_FAILED<TAB>…）。
  2  用法/参数/输入编码错误：stdout 为空，stderr 输出一行 ERROR<TAB>USAGE<TAB><中文说明>。
  成功时除结果行外 stdout 不输出其他内容；诊断与警告只写 stderr；失败时 stdout 为空。

容量与 Explorer 限制（2A 真实配额）:
  CAPACITY 与 status 的 display_text 使用 RFC 4331 服务端配额快照：
    容量：总计 X，已用 Y，可用 Z（IEC 二进制单位，两位小数）；
    服务端未同时提供合法 quota-used-bytes/quota-available-bytes 时显示 容量未知（服务端未提供配额）；
    WebClient 项显示 容量未知（WebClient 兼容模式不读取服务端配额）。
  未知容量时 WinFsp 卷信息 total=0/free=0，资源管理器可能不显示容量条或显示 0 字节，这不是网盘真实容量；
  应用绝不读取或显示 C: 等本地盘容量作为回退，也不伪造占位容量。

示例（均为占位符，请替换为实际地址与账号；不要把真实密码写进命令行历史）:
  winwebdav-cli list
  winwebdav-cli mount https://dav.example.com/dav --username alice --drive W: --password-env WEBDAV_PASSWORD
  printf 'your-password\n' | winwebdav-cli mount https://dav.example.com/dav --username alice --mode webclient
  winwebdav-cli mount --profile p_0123456789abcdef
  winwebdav-cli status
  winwebdav-cli unmount W:
"#;

/// WinFsp FLOSS 例外（vendor/winfsp/LICENSE.txt 条件 2）要求的完整版权句，必须逐字符一致。
/// 与 GUI 的 crates/winwebdav-app/src/license.rs 保持相同原文；CLI 仅依赖 core，故在此定义自己的共享常量。
const WINFSP_COPYRIGHT_NOTICE: &str =
    "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos";

/// WinFsp 官方项目仓库（固定 HTTPS 常量，不接受外部输入，不联网）。
const WINFSP_PROJECT_URL: &str = "https://github.com/winfsp/winfsp";

/// 准确区分自有源码与发行二进制的许可结构：不能说成“全部 MIT”。
const LICENSE_BRIEF_NOTE: &str = "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。";

/// WinFsp 独立第三方组件、LGPL 组件静态链接与完整声明位置。
const LICENSE_THIRD_PARTY_NOTE: &str = "WinFsp 是独立的第三方组件（GPLv3 + FLOSS 例外）；本程序运行时延迟加载已安装的官方 WinFsp 2.2。发行二进制还静态链接了上述 LGPL-3.0-only 组件，不能将整个二进制描述为仅 MIT；完整许可证、第三方声明与源码获取信息见随发行物提供的 THIRD-PARTY-NOTICES.txt、LICENSE 与安装目录。";

const LICENSE_NOTICE_HEADER: &str = "许可与第三方声明：";

/// --help 与 --version 共用的许可声明块（同一组常量，避免两处文案漂移）；纯常量，不读取文件或网络。
fn license_notice() -> String {
    format!(
        "{LICENSE_NOTICE_HEADER}\n{LICENSE_BRIEF_NOTE}\n{LICENSE_THIRD_PARTY_NOTE}\n{WINFSP_COPYRIGHT_NOTICE}\nWinFsp 仓库：{WINFSP_PROJECT_URL}\n"
    )
}

/// 完整帮助文本：原有 HELP_BODY 契约后追加许可声明，与原帮助同样输出到 stdout。
fn help_text() -> String {
    format!("{HELP_BODY}\n{}", license_notice())
}

/// --version/-V 文本：严格保留首行版本，空行后另起共享许可声明（评审 BLK-02）。
fn version_text() -> String {
    format!(
        "winwebdav-cli {}\n\n{}",
        winwebdav_core::APP_VERSION,
        license_notice()
    )
}

const WARNING_INSECURE_HTTP: &str = "WARNING\tINSECURE_HTTP\t警告：明文 HTTP 可能泄露用户名、密码与数据，请仅在可信网络使用；系统策略也可能阻止明文 HTTP 认证。";

#[derive(Debug)]
enum CliError {
    Usage(String),
    Core(CoreError),
    /// WinFsp 前台常驻收到终止信号后安全卸载失败（stderr 固定 ERROR\tUNMOUNT_FAILED\t…，退出 1）。
    UnmountFailed(String),
}

impl CliError {
    fn report(&self) -> ExitCode {
        match self {
            Self::Usage(detail) => report_usage(detail),
            Self::Core(error) => report_core(error),
            Self::UnmountFailed(detail) => {
                emit_stderr_line(&format!("ERROR\tUNMOUNT_FAILED\t{}", one_line(detail)));
                ExitCode::from(1)
            }
        }
    }
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

fn emit_stdout(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}

fn emit_stderr_line(line: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(line.as_bytes());
    let _ = stderr.write_all(b"\n");
    let _ = stderr.flush();
}

fn report_usage(detail: &str) -> ExitCode {
    emit_stderr_line(&format!("ERROR\tUSAGE\t{}", one_line(detail)));
    ExitCode::from(2)
}

fn report_core(error: &CoreError) -> ExitCode {
    emit_stderr_line(&format!(
        "ERROR\t{}\t{}",
        error.code.as_str(),
        one_line(&error.message)
    ));
    ExitCode::from(1)
}

fn wipe_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: byte 指向本函数独占的缓冲区；volatile 写降低清零被优化删除的可能。
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

/// 将 stdin 原始字节按 §9.2 转为 SecretString：UTF-8 必须有效；仅去掉末尾至多一个行结束符。
fn secret_from_stdin_bytes(raw: Vec<u8>) -> Result<SecretString, CliError> {
    let mut text = match String::from_utf8(raw) {
        Ok(text) => text,
        Err(error) => {
            let mut bytes = error.into_bytes();
            wipe_bytes(&mut bytes);
            return Err(CliError::Usage(String::from(
                "标准输入中的密码无法按 UTF-8 解码，未执行挂载。",
            )));
        }
    };
    let length = text.len();
    let keep = if text.ends_with("\r\n") {
        length - 2
    } else if text.ends_with('\n') || text.ends_with('\r') {
        length - 1
    } else {
        length
    };
    text.truncate(keep);
    Ok(SecretString::new(text))
}

fn read_stdin_password() -> Result<SecretString, CliError> {
    let mut raw = Vec::new();
    let result = std::io::stdin().lock().read_to_end(&mut raw);
    if result.is_err() {
        wipe_bytes(&mut raw);
        return Err(CliError::Usage(String::from(
            "无法读取标准输入以获取密码，未执行挂载。",
        )));
    }
    secret_from_stdin_bytes(raw)
}

fn secret_from_env_result(
    result: Result<String, std::env::VarError>,
) -> Result<SecretString, CliError> {
    match result {
        Ok(value) => Ok(SecretString::new(value)),
        Err(std::env::VarError::NotPresent) => Err(CliError::Usage(String::from(
            "指定的密码环境变量未定义，未执行挂载。",
        ))),
        Err(std::env::VarError::NotUnicode(_)) => Err(CliError::Usage(String::from(
            "指定的密码环境变量值不是有效的 Unicode 文本，未执行挂载。",
        ))),
    }
}

fn read_env_password(variable: &str) -> Result<SecretString, CliError> {
    secret_from_env_result(std::env::var(variable))
}

fn read_explicit_password(
    from_stdin: bool,
    from_env: Option<&str>,
) -> Result<Option<SecretString>, CliError> {
    if from_stdin {
        return Ok(Some(read_stdin_password()?));
    }
    if let Some(variable) = from_env {
        return Ok(Some(read_env_password(variable)?));
    }
    Ok(None)
}

fn url_is_http(url: &str) -> bool {
    match normalize_url(url) {
        Ok(canonical) => canonical.starts_with("http://"),
        Err(_) => false,
    }
}

/// 控制台控制事件（Ctrl+C / Ctrl+Break / 控制台关闭等）置位；主线程轮询后执行有界安全卸载。
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn console_control_handler(event: u32) -> i32 {
    // CTRL_C_EVENT=0, CTRL_BREAK_EVENT=1, CTRL_CLOSE_EVENT=2, CTRL_LOGOFF_EVENT=5, CTRL_SHUTDOWN_EVENT=6。
    match event {
        0 | 1 | 2 | 5 | 6 => {
            if STOP_REQUESTED.swap(true, Ordering::SeqCst) {
                // 第二次事件：交还系统默认处理，允许立即终止（不再保证优雅输出）。
                0
            } else {
                1
            }
        }
        _ => 0,
    }
}

fn summary_unmount_failure(outcome: &ShutdownOutcome) -> String {
    if outcome.failed.is_empty() {
        return "安全卸载失败或返回了未确认的失败状态。".to_owned();
    }
    let parts: Vec<String> = outcome
        .failed
        .iter()
        .map(|failure| {
            format!(
                "{}（{}）：{}",
                failure.drive,
                failure.mode.display_name(),
                failure.error.message
            )
        })
        .collect();
    format!(
        "安全卸载未完成，以下盘符可能仍在使用：{}。请关闭占用该盘符的文件或程序后重试退出。",
        parts.join("；")
    )
}

fn perform_mount(
    service: &WinWebDavService,
    request: MountRequestV2,
    warn_insecure_http: bool,
) -> Result<(), CliError> {
    if warn_insecure_http {
        emit_stderr_line(WARNING_INSECURE_HTTP);
    }
    let requested_mode = request.mode;
    if requested_mode == MountMode::WinFsp {
        STOP_REQUESTED.store(false, Ordering::SeqCst);
        // SAFETY: handler 为 extern "system" 且只做原子置位；注册发生在任何 WinFsp 调用之后仍有效的进程生命周期内。
        let registered = unsafe { SetConsoleCtrlHandler(Some(console_control_handler), 1) };
        if registered == 0 {
            return Err(CliError::Core(CoreError::new(
                winwebdav_core::ErrorCode::Internal,
                "无法注册控制台控制处理器，未开始挂载；请稍后重试。",
            )));
        }
    }
    let outcome: MountOutcomeV2 = match service.mount_v2(&request) {
        Ok(outcome) => outcome,
        Err(error) => {
            if requested_mode == MountMode::WinFsp {
                // SAFETY: 与上面的注册配对注销；失败不影响退出码。
                unsafe { SetConsoleCtrlHandler(Some(console_control_handler), 0) };
            }
            return Err(CliError::Core(error));
        }
    };
    match outcome.mode {
        MountMode::WebClient => {
            // v1 兼容一次性行为：只输出 MOUNTED 一行，映射由 Windows 会话保持；不打印容量数字。
            emit_stdout(&format!("MOUNTED\t{}\t{}\n", outcome.drive, outcome.url));
            Ok(())
        }
        MountMode::WinFsp => {
            // 三行 UTF-8 + LF，真实 TAB 分隔；stdout 仅成功结果行，状态提示不混入。
            emit_stdout(&format!(
                "MOUNTED\t{}\t{}\nMODE\t{}\nCAPACITY\t{}\n",
                outcome.drive,
                outcome.url,
                outcome.mode.as_str(),
                outcome.capacity.display_text()
            ));
            // 前台常驻：阻塞等待终止信号（25ms 轮询不占 CPU），虚拟盘由本进程托管。
            while !STOP_REQUESTED.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(25));
            }
            // 注销后执行有界安全卸载；第二次 Ctrl+C 已在 handler 中交还默认终止。
            // SAFETY: 与注册配对。
            unsafe { SetConsoleCtrlHandler(Some(console_control_handler), 0) };
            match service.shutdown() {
                Ok(shutdown) if shutdown.is_clean() => {
                    emit_stdout(&format!("UNMOUNTED\t{}\n", outcome.drive));
                    Ok(())
                }
                Ok(shutdown) => Err(CliError::UnmountFailed(summary_unmount_failure(&shutdown))),
                Err(error) => Err(CliError::UnmountFailed(format!(
                    "安全卸载调用失败：{}",
                    error.message
                ))),
            }
        }
    }
}

fn run_list() -> Result<(), CliError> {
    let service = WinWebDavService::new().map_err(CliError::Core)?;
    let drives = service.list_network_drives().map_err(CliError::Core)?;
    let mut output = String::new();
    for entry in drives {
        let ownership = if entry.managed { "managed" } else { "external" };
        output.push_str(&format!(
            "{}\t{}\t{}\n",
            entry.drive, ownership, entry.remote_name
        ));
    }
    emit_stdout(&output);
    Ok(())
}

fn cmd_list(args: &[String]) -> ExitCode {
    if !args.is_empty() {
        return report_usage("list 命令不接受任何选项或参数。");
    }
    match run_list() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(),
    }
}

fn winfsp_status_columns(availability: &WinFspAvailability) -> String {
    match availability {
        WinFspAvailability::Available { version } => format!("available\t{}", one_line(version)),
        WinFspAvailability::Unavailable { reason } => {
            let detail = match reason {
                WinFspUnavailableReason::NotInstalled => "NotInstalled".to_owned(),
                WinFspUnavailableReason::UnsupportedVersion { found } => {
                    format!("UnsupportedVersion:{}", one_line(found))
                }
                WinFspUnavailableReason::LoadFailed { .. } => "LoadFailed".to_owned(),
            };
            format!("unavailable\t{detail}")
        }
    }
}

fn format_status_lines(availability: &WinFspAvailability, drives: &[DriveInfo]) -> String {
    let mut output = format!("WINFS\t{}\n", winfsp_status_columns(availability));
    for entry in drives {
        let ownership = if entry.managed { "managed" } else { "external" };
        output.push_str(&format!(
            "DRIVE\t{}\t{}\t{}\t{}\t{}\n",
            entry.drive,
            entry.mode.as_str(),
            ownership,
            one_line(&entry.capacity.display_text()),
            one_line(&entry.remote_name),
        ));
    }
    output
}

fn run_status() -> Result<(), CliError> {
    let service = WinWebDavService::new().map_err(CliError::Core)?;
    // 先取完整视图：mounts.json 损坏/APPDATA 不可用等错误时 stdout 保持为空。
    let drives = service.list_drives().map_err(CliError::Core)?;
    // 可用性探测只读；不因 unavailable 退出非 0。
    let availability = winfsp_availability();
    emit_stdout(&format_status_lines(&availability, &drives));
    Ok(())
}

fn cmd_status(args: &[String]) -> ExitCode {
    if !args.is_empty() {
        return report_usage("status 命令不接受任何选项或参数。");
    }
    match run_status() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(),
    }
}

fn cmd_unmount(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        return report_usage("unmount 需要且只接受一个盘符参数（例如 W:）。");
    }
    if args[0].starts_with('-') {
        return report_usage("unmount 不接受选项；请直接提供盘符（例如 W:）。");
    }
    let drive = match DriveLetter::parse(&args[0]) {
        Ok(drive) => drive,
        Err(error) => return report_core(&error),
    };
    let result = (|| -> Result<(), CliError> {
        let service = WinWebDavService::new().map_err(CliError::Core)?;
        // v2 统一卸载：本进程自有 WinFsp（通常无）→ NotManaged 保护其他进程虚拟盘；否则走 WebClient 归属校验。
        let outcome = service.unmount_v2(drive).map_err(CliError::Core)?;
        emit_stdout(&format!("UNMOUNTED\t{}\n", outcome.drive));
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(),
    }
}

fn take_option_value(
    args: &[String],
    index: &mut usize,
    option: &'static str,
) -> Result<String, CliError> {
    match args.get(*index + 1) {
        Some(value) if !value.starts_with("--") => {
            *index += 1;
            Ok(value.clone())
        }
        _ => Err(CliError::Usage(format!("选项 {option} 缺少参数值。"))),
    }
}

fn run_mount(args: &[String]) -> Result<(), CliError> {
    let mut url: Option<String> = None;
    let mut profile_id: Option<String> = None;
    let mut username: Option<String> = None;
    let mut drive: Option<DriveLetter> = None;
    let mut password_stdin = false;
    let mut password_env: Option<String> = None;
    let mut allow_http = false;
    let mut mode: Option<MountMode> = None;

    let mut index = 0;
    while index < args.len() {
        let argument = args[index].as_str();
        match argument {
            "--username" => {
                if username.is_some() {
                    return Err(CliError::Usage(String::from("选项 --username 重复出现。")));
                }
                username = Some(take_option_value(args, &mut index, "--username")?);
            }
            "--profile" => {
                if profile_id.is_some() {
                    return Err(CliError::Usage(String::from("选项 --profile 重复出现。")));
                }
                profile_id = Some(take_option_value(args, &mut index, "--profile")?);
            }
            "--mode" => {
                let value = take_option_value(args, &mut index, "--mode")?;
                let Some(parsed) = MountMode::parse(&value) else {
                    return Err(CliError::Usage(String::from(
                        "--mode 只接受精确小写的 winfsp 或 webclient；缺省为 winfsp，不存在自动模式。",
                    )));
                };
                if let Some(previous) = mode {
                    if previous != parsed {
                        return Err(CliError::Usage(String::from(
                            "选项 --mode 重复出现且取值不同。",
                        )));
                    }
                }
                mode = Some(parsed);
            }
            "--drive" => {
                if drive.is_some() {
                    return Err(CliError::Usage(String::from("选项 --drive 重复出现。")));
                }
                let value = take_option_value(args, &mut index, "--drive")?;
                drive = Some(DriveLetter::parse(&value).map_err(CliError::Core)?);
            }
            "--password-env" => {
                if password_stdin || password_env.is_some() {
                    return Err(CliError::Usage(String::from(
                        "--password-stdin 与 --password-env 只能选择一种，且不能重复指定。",
                    )));
                }
                password_env = Some(take_option_value(args, &mut index, "--password-env")?);
            }
            "--password-stdin" => {
                if password_stdin || password_env.is_some() {
                    return Err(CliError::Usage(String::from(
                        "--password-stdin 与 --password-env 只能选择一种，且不能重复指定。",
                    )));
                }
                password_stdin = true;
            }
            "--allow-http" => {
                if allow_http {
                    return Err(CliError::Usage(String::from(
                        "选项 --allow-http 重复出现。",
                    )));
                }
                allow_http = true;
            }
            other if other.starts_with('-') => {
                // 不包含、不回显未知选项及其后的任何值（可能是用户误传的密码）。
                return Err(CliError::Usage(String::from(
                    "存在未知或不受支持的选项；请运行 winwebdav-cli --help 查看用法。",
                )));
            }
            other => {
                if url.is_some() {
                    return Err(CliError::Usage(String::from(
                        "mount 只接受一个 URL 位置参数。",
                    )));
                }
                url = Some(other.to_owned());
            }
        }
        index += 1;
    }

    match (url, profile_id) {
        (Some(_), Some(_)) => Err(CliError::Usage(String::from(
            "URL 位置参数与 --profile 不能同时使用（两种挂载模式互斥）。",
        ))),
        (None, None) => Err(CliError::Usage(String::from(
            "缺少要挂载的 URL（直接模式）或 --profile <PROFILE_ID>（配置模式）。",
        ))),
        (Some(url), None) => {
            let Some(username) = username else {
                return Err(CliError::Usage(String::from(
                    "直接挂载模式必须通过 --username <NAME> 提供用户名。",
                )));
            };
            let explicit = read_explicit_password(password_stdin, password_env.as_deref())?;
            let password = match explicit {
                Some(secret) => PasswordSource::Inline(secret),
                None => PasswordSource::Inline(SecretString::new("")),
            };
            let service = WinWebDavService::new().map_err(CliError::Core)?;
            let warn_insecure_http = allow_http && url_is_http(&url);
            let request = MountRequestV2 {
                url,
                drive,
                username,
                password,
                allow_http,
                mode: mode.unwrap_or_default(),
            };
            perform_mount(&service, request, warn_insecure_http)
        }
        (None, Some(profile_id)) => {
            if username.is_some() {
                return Err(CliError::Usage(String::from(
                    "配置模式（--profile）不接受 --username；用户名取自已保存的配置。",
                )));
            }
            let explicit = read_explicit_password(password_stdin, password_env.as_deref())?;
            let service = WinWebDavService::new().map_err(CliError::Core)?;
            let profile = service.get_profile(&profile_id).map_err(CliError::Core)?;
            let password = match explicit {
                Some(secret) => PasswordSource::Inline(secret),
                None => PasswordSource::Saved {
                    profile_id: profile.id.clone(),
                },
            };
            let target_drive = drive.or(match profile.drive {
                DrivePreference::Auto => None,
                DrivePreference::Fixed(fixed) => Some(fixed),
            });
            let warn_insecure_http = allow_http && url_is_http(&profile.url);
            let request = MountRequestV2 {
                url: profile.url,
                drive: target_drive,
                username: profile.username,
                password,
                allow_http,
                mode: mode.unwrap_or_default(),
            };
            perform_mount(&service, request, warn_insecure_http)
        }
    }
}

fn cmd_mount(args: &[String]) -> ExitCode {
    if args.len() == 1 && matches!(args[0].as_str(), "--help" | "-h") {
        emit_stdout(&help_text());
        return ExitCode::SUCCESS;
    }
    match run_mount(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(),
    }
}

fn run(args: Vec<String>) -> ExitCode {
    let Some(command) = args.first() else {
        return report_usage("缺少命令；请运行 winwebdav-cli --help 查看用法。");
    };
    let rest = &args[1..];
    match command.as_str() {
        "--help" | "-h" => {
            if rest.is_empty() {
                emit_stdout(&help_text());
                ExitCode::SUCCESS
            } else {
                report_usage("--help 不接受额外参数。")
            }
        }
        "--version" | "-V" => {
            if rest.is_empty() {
                emit_stdout(&version_text());
                ExitCode::SUCCESS
            } else {
                report_usage("--version 不接受额外参数。")
            }
        }
        "list" => cmd_list(rest),
        "status" => cmd_status(rest),
        "mount" => cmd_mount(rest),
        "unmount" => cmd_unmount(rest),
        _ => report_usage("未知命令；请运行 winwebdav-cli --help 查看可用命令与用法。"),
    }
}

fn main() -> ExitCode {
    let mut args = Vec::new();
    for raw in std::env::args_os().skip(1) {
        match raw.into_string() {
            Ok(value) => args.push(value),
            Err(_) => {
                return report_usage("命令行参数包含无法按 Unicode 解码的内容。");
            }
        }
    }
    run(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdin_password_strips_at_most_one_trailing_line_ending_only() {
        let cases = [
            ("secret\r\n", "secret"),
            ("secret\n", "secret"),
            ("secret\r", "secret"),
            ("secret\r\n\r\n", "secret\r\n"),
            ("secret\n\n", "secret\n"),
            ("secret\r\r", "secret\r"),
            ("secret\n\r", "secret\n"),
            ("", ""),
            ("\r\n", ""),
            ("\n", ""),
            ("\r", ""),
            ("  pass with spaces \t\n", "  pass with spaces \t"),
            ("  leading-spaces", "  leading-spaces"),
            ("inner\nline\r\n", "inner\nline"),
            ("非ASCII密码-🔐\r\n", "非ASCII密码-🔐"),
            ("no-ending", "no-ending"),
        ];
        for (raw, expected) in cases {
            let secret =
                secret_from_stdin_bytes(raw.as_bytes().to_vec()).expect("valid UTF-8 stdin");
            assert_eq!(secret.expose_secret(), expected, "raw {raw:?}");
            if !expected.trim().is_empty() {
                assert!(!format!("{secret:?}").contains(expected.trim()));
            }
        }
    }

    #[test]
    fn stdin_invalid_utf8_is_usage_error_and_does_not_echo_bytes() {
        let raw = vec![b's', b'e', b'c', b'r', b'e', b't', 0xff, 0xfe, b'!'];
        let error = secret_from_stdin_bytes(raw).expect_err("invalid UTF-8 must be rejected");
        match error {
            CliError::Usage(message) => {
                assert!(message.contains("UTF-8"));
                assert!(!message.contains("secret"));
                assert!(!message.contains('\r') && !message.contains('\n'));
            }
            CliError::Core(_) | CliError::UnmountFailed(_) => {
                panic!("invalid input must be a usage error")
            }
        }
    }

    #[test]
    fn env_password_value_is_used_verbatim_and_failures_are_usage_errors() {
        for value in ["", "  spaced \t", "line1\nline2", "密码🔐", " padded "] {
            let secret = secret_from_env_result(Ok(value.to_owned())).expect("env value");
            assert_eq!(secret.expose_secret(), value);
        }
        let missing = secret_from_env_result(Err(std::env::VarError::NotPresent))
            .expect_err("missing env must fail");
        match missing {
            CliError::Usage(message) => assert!(message.contains("未定义")),
            CliError::Core(_) | CliError::UnmountFailed(_) => {
                panic!("missing env must be usage error")
            }
        }
        let non_unicode = secret_from_env_result(Err(std::env::VarError::NotUnicode(
            std::ffi::OsString::from("opaque-value"),
        )))
        .expect_err("non-unicode env must fail");
        match non_unicode {
            CliError::Usage(message) => {
                assert!(message.contains("Unicode"));
                assert!(!message.contains("opaque-value"));
            }
            CliError::Core(_) | CliError::UnmountFailed(_) => {
                panic!("non-unicode env must be usage error")
            }
        }
    }

    #[test]
    fn insecure_http_warning_is_detected_from_normalized_url_only_when_allowed() {
        assert!(url_is_http("http://example.com/dav"));
        assert!(url_is_http("HTTP://Example.COM:80/dav/"));
        assert!(url_is_http(" http://127.0.0.1:8080/dav "));
        assert!(!url_is_http("https://example.com/dav"));
        assert!(!url_is_http("example.com/dav"));
        assert!(!url_is_http("example.com:8080/dav"));
        assert!(!url_is_http("http://example.com:0/dav"));
        assert!(!url_is_http("ftp://example.com/dav"));
        assert!(!url_is_http(""));
        assert!(WARNING_INSECURE_HTTP.starts_with("WARNING\tINSECURE_HTTP\t"));
        assert!(!WARNING_INSECURE_HTTP.contains('\n') && !WARNING_INSECURE_HTTP.contains('\r'));
    }

    #[test]
    fn help_documents_all_commands_options_password_sources_exit_codes_and_warning() {
        let help = help_text();
        for needle in [
            "--help",
            "--version",
            "list",
            "mount",
            "unmount",
            "--username",
            "--profile",
            "--drive",
            "--password-stdin",
            "--password-env",
            "--allow-http",
            "WARNING",
            "INSECURE_HTTP",
            "DPAPI",
            "环境变量",
            "--password",
            "-p",
            "退出码",
            "ERROR",
            "USAGE",
            "MOUNTED",
            "UNMOUNTED",
            "managed",
            "external",
            "dav.example.com",
            "p_0123456789abcdef",
            WINFSP_COPYRIGHT_NOTICE,
            WINFSP_PROJECT_URL,
            "MIT",
            "LGPL-3.0-only",
        ] {
            assert!(help.contains(needle), "help must mention {needle:?}");
        }
        for exit_code in ["0", "1", "2"] {
            assert!(help.contains(exit_code));
        }
    }

    #[test]
    fn license_notice_is_exact_and_shared_by_help_and_version_without_drift() {
        // 独立字面量：防止完整版权句被全角符号、ASCII 替换或多余空白悄悄改写。
        assert_eq!(
            WINFSP_COPYRIGHT_NOTICE,
            "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
        );
        assert_eq!(WINFSP_PROJECT_URL, "https://github.com/winfsp/winfsp");
        assert!(WINFSP_COPYRIGHT_NOTICE.is_ascii());
        assert!(!WINFSP_COPYRIGHT_NOTICE.contains('©'));
        assert_eq!(
            LICENSE_BRIEF_NOTE,
            "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。"
        );
        for needle in [
            "WinFsp 是独立的第三方组件",
            "GPLv3 + FLOSS 例外",
            "官方 WinFsp 2.2",
            "静态链接",
            "不能将整个二进制描述为仅 MIT",
            "THIRD-PARTY-NOTICES.txt",
        ] {
            assert!(LICENSE_THIRD_PARTY_NOTE.contains(needle), "{needle}");
        }

        let notice = license_notice();
        assert!(notice.starts_with("许可与第三方声明：\n"));
        assert!(notice.ends_with('\n'));
        assert_eq!(notice.matches(WINFSP_COPYRIGHT_NOTICE).count(), 1);
        assert_eq!(notice.matches(WINFSP_PROJECT_URL).count(), 1);
        // 版权句与链接各自独占一行：逐字符、无缩进或尾随装饰。
        let lines: Vec<&str> = notice.lines().collect();
        assert!(lines.contains(&WINFSP_COPYRIGHT_NOTICE));
        assert!(lines.contains(&"WinFsp 仓库：https://github.com/winfsp/winfsp"));
        assert!(lines.contains(&LICENSE_BRIEF_NOTE));
        assert!(lines.contains(&LICENSE_THIRD_PARTY_NOTE));

        // --help 文本 = 原有 HELP_BODY 契约 + 空行 + 同一许可块；旧帮助全部保留。
        let help = help_text();
        assert!(help.starts_with(HELP_BODY));
        assert!(help.ends_with(&notice));
        assert_eq!(help.matches(WINFSP_COPYRIGHT_NOTICE).count(), 1);
        assert_eq!(help.matches(WINFSP_PROJECT_URL).count(), 1);
        assert!(help.contains("--mode"));
        assert!(help.contains("status"));

        // --version 文本：首行仍是严格的 winwebdav-cli <版本>，空行之后才是同一许可块。
        let version = version_text();
        let expected_first = format!("winwebdav-cli {}", winwebdav_core::APP_VERSION);
        assert_eq!(version.lines().next(), Some(expected_first.as_str()));
        assert_eq!(version, format!("{expected_first}\n\n{}", license_notice()));
        assert_eq!(version.matches(WINFSP_COPYRIGHT_NOTICE).count(), 1);
        assert_eq!(version.matches(WINFSP_PROJECT_URL).count(), 1);
        assert_eq!(version.matches("LGPL-3.0-only").count(), 2);
        assert!(version.contains("WinWebDAV 自身源码采用 MIT 许可证"));
        assert!(!version.contains("本项目全部采用 MIT"));
    }

    #[test]
    fn status_formats_available_and_unavailable_winfsp_reasons_without_sensitive_detail() {
        use winwebdav_core::{WinFspAvailability, WinFspUnavailableReason};
        assert_eq!(
            format_status_lines(
                &WinFspAvailability::Available {
                    version: "2.2".to_owned()
                },
                &[]
            ),
            "WINFS\tavailable\t2.2\n"
        );
        for (availability, expected) in [
            (
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::NotInstalled,
                },
                "WINFS\tunavailable\tNotInstalled\n",
            ),
            (
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::UnsupportedVersion {
                        found: "2.1".to_owned(),
                    },
                },
                "WINFS\tunavailable\tUnsupportedVersion:2.1\n",
            ),
            (
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::LoadFailed { win32_code: 126 },
                },
                "WINFS\tunavailable\tLoadFailed\n",
            ),
        ] {
            assert_eq!(format_status_lines(&availability, &[]), expected);
        }
    }

    #[test]
    fn status_lines_use_real_winfsp_mode_and_capacity_text_for_known_unknown_and_webclient() {
        use winwebdav_core::{
            CapacityReport, CapacityUnknownReason, DriveInfo, MountMode, WinFspAvailability,
        };
        let gib = 1024u64 * 1024 * 1024;
        let drives = vec![
            DriveInfo {
                drive: DriveLetter::parse("W:").unwrap(),
                remote_name: "https://dav.example.test/webdav".to_owned(),
                managed: true,
                mode: MountMode::WinFsp,
                capacity: CapacityReport::Known {
                    total_bytes: 10 * gib,
                    free_bytes: 9 * gib,
                    used_bytes: gib,
                },
            },
            DriveInfo {
                drive: DriveLetter::parse("X:").unwrap(),
                remote_name: "https://unknown.example.test/webdav".to_owned(),
                managed: true,
                mode: MountMode::WinFsp,
                capacity: CapacityReport::Unknown {
                    reason: CapacityUnknownReason::NotProvided,
                },
            },
            DriveInfo {
                drive: DriveLetter::parse("Z:").unwrap(),
                remote_name: "SMB-external-share".to_owned(),
                managed: false,
                mode: MountMode::WebClient,
                capacity: CapacityReport::Unknown {
                    reason: CapacityUnknownReason::WebClientMode,
                },
            },
        ];
        let output = format_status_lines(
            &WinFspAvailability::Available {
                version: "2.2".to_owned(),
            },
            &drives,
        );
        assert_eq!(
            output,
            [
                "WINFS\tavailable\t2.2",
                "DRIVE\tW:\twinfsp\tmanaged\t容量：总计 10.00 GiB，已用 1.00 GiB，可用 9.00 GiB\thttps://dav.example.test/webdav",
                "DRIVE\tX:\twinfsp\tmanaged\t容量未知（服务端未提供配额）\thttps://unknown.example.test/webdav",
                "DRIVE\tZ:\twebclient\texternal\t容量未知（WebClient 兼容模式不读取服务端配额）\tSMB-external-share",
                "",
            ]
            .join("\n")
        );
        // 列内不得夹带 Tab/换行（防止 remote_name / capacity 文案破坏脚本列）。
        for line in output.lines() {
            let columns = line.split('\t').count();
            assert!(
                columns == 3 || columns == 6,
                "unexpected column count {columns}: {line:?}"
            );
        }
    }
}
