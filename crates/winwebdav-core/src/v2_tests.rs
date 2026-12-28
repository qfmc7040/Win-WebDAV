//! v2 核心编排单测：fake 虚拟盘后端 + fake WNet，验证模式分派、错误映射、账本与 shutdown 归属。
//! 这些是纯编排/映射测试；真实 WinFsp 挂载由 fs crate 与独立验证负责。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use winwebdav_fs::{
    CapacityReport, CapacityUnknownReason, DiskDrive, FsError, FsErrorKind, FsResult,
    VirtualDiskInfo, VirtualDiskOptions, VirtualDiskState, VirtualUnmountOutcome,
};

use crate::backend::{BackendConnection, MountBackend};
use crate::drive::{DriveLetter, NetworkDrive};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::secret::SecretString;
use crate::service::WebDavService;
use crate::state;
use crate::v2::{mapped_code, MountMode, MountRequestV2, VirtualDiskBackend};

#[derive(Default)]
struct WnetState {
    occupied: Vec<DriveLetter>,
    connections: BTreeMap<DriveLetter, String>,
    connect_calls: Vec<(DriveLetter, String)>,
    disconnect_calls: Vec<DriveLetter>,
    publish_calls: Vec<DriveLetter>,
    remove_calls: Vec<DriveLetter>,
    fail_disconnect: bool,
    fail_remove: bool,
}

#[derive(Clone, Default)]
struct FakeWnet {
    state: Arc<Mutex<WnetState>>,
}

impl FakeWnet {
    fn new() -> Self {
        Self::default()
    }
    fn state(&self) -> std::sync::MutexGuard<'_, WnetState> {
        self.state.lock().unwrap()
    }
    fn add_external(&self, drive: &str, remote: &str) {
        let mut state = self.state();
        let drive = DriveLetter::parse(drive).unwrap();
        state.occupied.push(drive);
        state.connections.insert(drive, remote.to_owned());
    }
    fn occupy_local(&self, drive: &str) {
        self.state()
            .occupied
            .push(DriveLetter::parse(drive).unwrap());
    }
}

impl MountBackend for FakeWnet {
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>> {
        Ok(self.state().occupied.clone())
    }
    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>> {
        Ok(self
            .state()
            .connections
            .iter()
            .map(|(drive, remote)| BackendConnection {
                drive: *drive,
                remote_name: remote.clone(),
            })
            .collect())
    }
    fn query_connection(&self, drive: DriveLetter) -> CoreResult<Option<String>> {
        Ok(self.state().connections.get(&drive).cloned())
    }
    fn connect(
        &self,
        drive: DriveLetter,
        url: &str,
        _username: &str,
        _password: &SecretString,
    ) -> CoreResult<()> {
        let mut state = self.state();
        state.connect_calls.push((drive, url.to_owned()));
        state.occupied.push(drive);
        state.connections.insert(drive, url.to_owned());
        Ok(())
    }
    fn disconnect(&self, drive: DriveLetter) -> CoreResult<()> {
        let mut state = self.state();
        state.disconnect_calls.push(drive);
        if state.fail_disconnect {
            return Err(CoreError::with_win32(
                ErrorCode::UnmountFailed,
                "合成断开失败",
                5,
            ));
        }
        state.connections.remove(&drive);
        state.occupied.retain(|item| *item != drive);
        Ok(())
    }
    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool {
        recorded_url == current_remote_name
    }
    fn publish_network_location(&self, drive: DriveLetter) -> CoreResult<()> {
        self.state().publish_calls.push(drive);
        Ok(())
    }
    fn remove_network_location(&self, drive: DriveLetter) -> CoreResult<()> {
        let mut state = self.state();
        state.remove_calls.push(drive);
        if state.fail_remove {
            return Err(CoreError::new(
                ErrorCode::UnmountFailed,
                "合成快捷方式移除失败",
            ));
        }
        Ok(())
    }
}

#[derive(Default)]
struct FsState {
    mount_error: Option<FsError>,
    mount_calls: Vec<(VirtualDiskOptions, String)>,
    disks: BTreeMap<DiskDrive, VirtualDiskInfo>,
    fail_unmount: Vec<DiskDrive>,
    unmount_calls: Vec<DiskDrive>,
    refresh_calls: Vec<DiskDrive>,
    refresh_error: bool,
    refresh_override: BTreeMap<DiskDrive, CapacityReport>,
    mount_capacity: Option<CapacityReport>,
}

#[derive(Clone, Default)]
struct FakeFs {
    state: Arc<Mutex<FsState>>,
}

fn dd(text: &str) -> DiskDrive {
    DiskDrive::parse(text).unwrap()
}

fn capacity_1g() -> CapacityReport {
    CapacityReport::Known {
        total_bytes: 4 * 1024 * 1024 * 1024,
        free_bytes: 3 * 1024 * 1024 * 1024,
        used_bytes: 1024 * 1024 * 1024,
    }
}

impl FakeFs {
    fn new() -> Self {
        Self::default()
    }
    fn state(&self) -> std::sync::MutexGuard<'_, FsState> {
        self.state.lock().unwrap()
    }
    fn insert_disk(
        &self,
        drive: &str,
        url: &str,
        state: VirtualDiskState,
        capacity: CapacityReport,
    ) {
        let drive = dd(drive);
        self.state().disks.insert(
            drive,
            VirtualDiskInfo {
                drive,
                url: url.to_owned(),
                state,
                capacity,
            },
        );
    }
}

impl VirtualDiskBackend for FakeFs {
    fn mount(&self, options: &VirtualDiskOptions, password: &str) -> FsResult<VirtualDiskInfo> {
        let mut state = self.state();
        state
            .mount_calls
            .push((options.clone(), password.to_owned()));
        if let Some(error) = state.mount_error.clone() {
            return Err(error);
        }
        let drive = match options.drive {
            Some(drive) => {
                if state.disks.contains_key(&drive) {
                    return Err(FsError::new(FsErrorKind::DriveInUse, "盘符已被占用"));
                }
                drive
            }
            None => (b'D'..=b'Z')
                .rev()
                .map(|letter| DiskDrive::parse(&(letter as char).to_string()).unwrap())
                .find(|drive| !state.disks.contains_key(drive))
                .ok_or_else(|| FsError::new(FsErrorKind::NoFreeDriveLetter, "没有空闲盘符"))?,
        };
        let info = VirtualDiskInfo {
            drive,
            url: options.url.clone(),
            state: VirtualDiskState::Mounted,
            capacity: state.mount_capacity.unwrap_or(CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided,
            }),
        };
        state.disks.insert(drive, info.clone());
        Ok(info)
    }
    fn unmount(&self, drive: DiskDrive) -> FsResult<VirtualUnmountOutcome> {
        let mut state = self.state();
        state.unmount_calls.push(drive);
        if state.fail_unmount.contains(&drive) {
            return Err(FsError::with_code(
                FsErrorKind::UnmountFailed,
                "合成停止失败",
                32,
            ));
        }
        match state.disks.remove(&drive) {
            Some(info) => Ok(VirtualUnmountOutcome {
                drive,
                url: info.url,
            }),
            None => Err(FsError::new(FsErrorKind::NotManaged, "不在表内")),
        }
    }
    fn list(&self) -> Vec<VirtualDiskInfo> {
        self.state().disks.values().cloned().collect()
    }
    fn status(&self, drive: DiskDrive) -> Option<VirtualDiskInfo> {
        self.state().disks.get(&drive).cloned()
    }
    fn refresh_capacity(&self, drive: DiskDrive) -> FsResult<CapacityReport> {
        let mut state = self.state();
        state.refresh_calls.push(drive);
        if state.refresh_error {
            return Err(FsError::new(FsErrorKind::NetworkError, "合成刷新失败"));
        }
        let fresh = state.refresh_override.get(&drive).copied();
        if let Some(capacity) = fresh {
            if let Some(info) = state.disks.get_mut(&drive) {
                info.capacity = capacity;
            }
            Ok(capacity)
        } else if let Some(info) = state.disks.get(&drive) {
            Ok(info.capacity)
        } else {
            Err(FsError::new(FsErrorKind::NotConnected, "不存在"))
        }
    }
}

struct TempData(PathBuf);
impl TempData {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "winwebdav-core-v2-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempData {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn service(tag: &str) -> (WebDavService<FakeWnet>, TempData, FakeWnet, FakeFs) {
    let wnet = FakeWnet::new();
    let fs = FakeFs::new();
    let dir = TempData::new(tag);
    let svc =
        WebDavService::with_virtual_disks(wnet.clone(), Arc::new(fs.clone()), &dir.0).unwrap();
    (svc, dir, wnet, fs)
}

fn request(mode: MountMode) -> MountRequestV2 {
    MountRequestV2 {
        url: "https://dav.example.test/webdav".to_owned(),
        drive: Some(DriveLetter::parse("W").unwrap()),
        username: "alice".to_owned(),
        password: crate::secret::PasswordSource::Inline(SecretString::new("synthetic-pw")),
        allow_http: false,
        mode,
    }
}

#[test]
fn mount_mode_contract_strings_and_default() {
    assert_eq!(MountMode::default(), MountMode::WinFsp);
    assert_eq!(MountMode::ALL, [MountMode::WinFsp, MountMode::WebClient]);
    assert_eq!(MountMode::WinFsp.as_str(), "winfsp");
    assert_eq!(MountMode::WebClient.as_str(), "webclient");
    assert_eq!(MountMode::parse("winfsp"), Some(MountMode::WinFsp));
    assert_eq!(MountMode::parse("webclient"), Some(MountMode::WebClient));
    for bad in ["WinFsp", "WEBclient", "auto", "", " webclient", "winfsp "] {
        assert_eq!(MountMode::parse(bad), None, "{bad:?}");
    }
    assert_eq!(MountMode::WinFsp.display_name(), "应用内虚拟盘（WinFsp）");
    assert_eq!(MountMode::WebClient.display_name(), "WebClient 兼容模式");
    assert_eq!(MountMode::WinFsp.to_string(), "winfsp");
    assert_eq!(ErrorCode::WinFspUnavailable.as_str(), "WINFS_UNAVAILABLE");
}

#[test]
fn every_fs_error_kind_maps_to_frozen_core_code() {
    let cases = [
        (FsErrorKind::InvalidUrl, ErrorCode::InvalidUrl),
        (FsErrorKind::UnsupportedScheme, ErrorCode::UnsupportedScheme),
        (
            FsErrorKind::InsecureHttpNotAllowed,
            ErrorCode::InsecureHttpNotAllowed,
        ),
        (
            FsErrorKind::InvalidCredentials,
            ErrorCode::InvalidCredentials,
        ),
        (
            FsErrorKind::InvalidDriveLetter,
            ErrorCode::InvalidDriveLetter,
        ),
        (FsErrorKind::DriveInUse, ErrorCode::DriveInUse),
        (FsErrorKind::NoFreeDriveLetter, ErrorCode::NoFreeDriveLetter),
        (FsErrorKind::WinFspUnavailable, ErrorCode::WinFspUnavailable),
        (
            FsErrorKind::AuthenticationFailed,
            ErrorCode::AuthenticationFailed,
        ),
        (FsErrorKind::NetworkError, ErrorCode::NetworkError),
        (FsErrorKind::MountFailed, ErrorCode::MountFailed),
        (FsErrorKind::NotManaged, ErrorCode::NotManaged),
        (FsErrorKind::NotConnected, ErrorCode::NotConnected),
        (FsErrorKind::UnmountFailed, ErrorCode::UnmountFailed),
        (FsErrorKind::Internal, ErrorCode::Internal),
    ];
    for (fs_kind, core_code) in cases {
        assert_eq!(mapped_code(fs_kind), core_code, "{fs_kind:?}");
    }
    let mapped = crate::v2::map_fs_error(FsError::with_code(
        FsErrorKind::AuthenticationFailed,
        "认证被拒绝\n第二行",
        1223,
    ));
    assert_eq!(mapped.code, ErrorCode::AuthenticationFailed);
    assert_eq!(mapped.win32_code, Some(1223));
    assert!(!mapped.message.contains('\n'));
}

#[test]
fn winfsp_unavailable_returns_actionable_error_and_never_touches_wnet_or_mounts() {
    let (svc, dir, wnet, fs) = service("unavailable");
    fs.state().mount_error = Some(FsError::new(
        FsErrorKind::WinFspUnavailable,
        "未安装官方 WinFsp 2.2 运行时",
    ));
    let err = svc.mount_v2(&request(MountMode::WinFsp)).unwrap_err();
    assert_eq!(err.code, ErrorCode::WinFspUnavailable);
    assert_eq!(err.code.as_str(), "WINFS_UNAVAILABLE");
    for needle in [
        "未安装官方 WinFsp 2.2 运行时",
        "安装官方 WinFsp 2.2",
        "显式",
        "WebClient 兼容模式",
    ] {
        assert!(err.message.contains(needle), "{needle}: {}", err.message);
    }
    assert_eq!(
        fs.state().mount_calls.len(),
        1,
        "WinFsp mode must try fs once"
    );
    let w = wnet.state();
    assert!(w.connect_calls.is_empty());
    assert!(w.disconnect_calls.is_empty());
    assert!(w.publish_calls.is_empty());
    assert!(w.remove_calls.is_empty());
    drop(w);
    assert!(
        !state::mounts_path(&dir.0).exists(),
        "WinFsp mount must not write mounts.json"
    );
    assert!(svc.list_drives().unwrap().is_empty());
}

#[test]
fn winfsp_success_uses_normalized_request_capacity_and_no_wnet_state() {
    let (svc, dir, wnet, fs) = service("winfsp-ok");
    fs.state().mount_capacity = Some(capacity_1g());
    // 预先放一条与 WinFsp 无关的外部 WNet 记录，确认 WinFsp 路径不修改它。
    state::save_mounts(&dir.0, &[]).unwrap();
    let before = std::fs::read(state::mounts_path(&dir.0)).unwrap();
    let mut req = request(MountMode::WinFsp);
    req.url = "HTTPS://DAV.Example.TEST/webdav".to_owned();
    req.username = "  alice  ".to_owned();
    let outcome = svc.mount_v2(&req).unwrap();
    assert_eq!(outcome.drive.to_string(), "W:");
    assert_eq!(outcome.mode, MountMode::WinFsp);
    assert_eq!(outcome.url, "https://dav.example.test/webdav");
    assert!(outcome.warnings.is_empty());
    assert_eq!(outcome.capacity, capacity_1g());
    assert_eq!(
        stdout_capacity(outcome.capacity),
        "容量：总计 4.00 GiB，已用 1.00 GiB，可用 3.00 GiB"
    );
    {
        let s = fs.state();
        assert_eq!(s.mount_calls.len(), 1);
        let (options, password) = &s.mount_calls[0];
        assert_eq!(options.url, outcome.url);
        assert_eq!(options.username, "alice");
        assert_eq!(options.drive, Some(dd("W:")));
        assert!(!options.allow_http);
        assert_eq!(password, "synthetic-pw");
    }
    let w = wnet.state();
    assert!(w.connect_calls.is_empty() && w.disconnect_calls.is_empty());
    assert!(w.publish_calls.is_empty() && w.remove_calls.is_empty());
    drop(w);
    assert_eq!(
        std::fs::read(state::mounts_path(&dir.0)).unwrap(),
        before,
        "WinFsp must not rewrite mounts.json"
    );
    assert!(state::load_mounts(&dir.0).unwrap().is_empty());
    let drives = svc.list_drives().unwrap();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].mode, MountMode::WinFsp);
    assert!(drives[0].managed);
    assert_eq!(drives[0].remote_name, outcome.url);
    assert_eq!(drives[0].capacity, capacity_1g());
}

fn stdout_capacity(c: CapacityReport) -> String {
    c.display_text()
}

#[test]
fn winfsp_unknown_capacity_text_is_honest_and_never_uses_local_fallback() {
    let (svc, _dir, _wnet, fs) = service("winfsp-unknown");
    let outcome = svc.mount_v2(&request(MountMode::WinFsp)).unwrap();
    assert_eq!(
        outcome.capacity,
        CapacityReport::Unknown {
            reason: CapacityUnknownReason::NotProvided
        }
    );
    assert_eq!(
        outcome.capacity.display_text(),
        "容量未知（服务端未提供配额）"
    );
    // list 刷新失败时保留旧快照，且列表不失败。
    fs.state().refresh_error = true;
    let drives = svc.list_drives().unwrap();
    assert_eq!(
        drives[0].capacity.display_text(),
        "容量未知（服务端未提供配额）"
    );
    assert_eq!(fs.state().refresh_calls.len(), 1);
    // 刷新成功且提供真实配额时更新快照。
    fs.state().refresh_error = false;
    fs.state().refresh_override.insert(dd("W:"), capacity_1g());
    let drives = svc.list_drives().unwrap();
    assert_eq!(drives[0].capacity, capacity_1g());
    assert_eq!(fs.state().refresh_calls.len(), 2);
}

#[test]
fn input_validation_precedes_backend_and_unavailable_never_masks_it() {
    let (svc, _dir, wnet, fs) = service("validation-order");
    fs.state().mount_error = Some(FsError::new(FsErrorKind::WinFspUnavailable, "未安装"));
    let mut bad_url = request(MountMode::WinFsp);
    bad_url.url = "ftp://example.test/dav".to_owned();
    assert_eq!(
        svc.mount_v2(&bad_url).unwrap_err().code,
        ErrorCode::UnsupportedScheme
    );
    let mut insecure = request(MountMode::WinFsp);
    insecure.url = "http://example.test/dav".to_owned();
    insecure.allow_http = false;
    assert_eq!(
        svc.mount_v2(&insecure).unwrap_err().code,
        ErrorCode::InsecureHttpNotAllowed
    );
    let mut bad_user = request(MountMode::WinFsp);
    bad_user.username = "   ".to_owned();
    assert_eq!(
        svc.mount_v2(&bad_user).unwrap_err().code,
        ErrorCode::InvalidCredentials
    );
    let mut nul_pw = request(MountMode::WinFsp);
    nul_pw.password = crate::secret::PasswordSource::Inline(SecretString::new("a\0b"));
    assert_eq!(
        svc.mount_v2(&nul_pw).unwrap_err().code,
        ErrorCode::InvalidCredentials
    );
    // 上述均在调用任何后端前失败。
    assert!(fs.state().mount_calls.is_empty());
    assert!(wnet.state().connect_calls.is_empty());
    // 校验通过后才触达 fs，并得到 WinFspUnavailable。
    assert_eq!(
        svc.mount_v2(&request(MountMode::WinFsp)).unwrap_err().code,
        ErrorCode::WinFspUnavailable
    );
    assert_eq!(fs.state().mount_calls.len(), 1);
    assert!(wnet.state().connect_calls.is_empty());
}

#[test]
fn http_allowed_warning_only_for_http_and_cli_style_flags() {
    let (svc, _dir, wnet, fs) = service("http-warning");
    let mut req = request(MountMode::WinFsp);
    req.url = "HTTP://Example.TEST:80/dav/".to_owned();
    req.allow_http = true;
    let outcome = svc.mount_v2(&req).unwrap();
    assert_eq!(outcome.url, "http://example.test/dav");
    assert_eq!(outcome.warnings, vec![crate::MountWarning::InsecureHttp]);
    let (options, _) = &fs.state().mount_calls[0];
    assert!(options.allow_http);
    assert!(wnet.state().connect_calls.is_empty());
}

#[test]
fn webclient_mode_uses_only_v1_backend_writes_mounts_and_reports_webclient_unknown() {
    let (svc, dir, wnet, fs) = service("webclient-ok");
    let outcome = svc.mount_v2(&request(MountMode::WebClient)).unwrap();
    assert_eq!(outcome.mode, MountMode::WebClient);
    assert_eq!(outcome.drive.to_string(), "W:");
    assert_eq!(outcome.url, "https://dav.example.test/webdav");
    assert!(outcome.warnings.is_empty());
    assert_eq!(
        outcome.capacity,
        CapacityReport::Unknown {
            reason: CapacityUnknownReason::WebClientMode
        }
    );
    assert_eq!(
        outcome.capacity.display_text(),
        "容量未知（WebClient 兼容模式不读取服务端配额）"
    );
    assert!(
        fs.state().mount_calls.is_empty(),
        "WebClient mode must never touch fs"
    );
    {
        let w = wnet.state();
        assert_eq!(w.connect_calls.len(), 1);
        assert_eq!(w.connect_calls[0].0.to_string(), "W:");
        assert_eq!(w.connect_calls[0].1, outcome.url);
        assert_eq!(w.publish_calls, vec![DriveLetter::parse("W").unwrap()]);
    }
    let records = state::load_mounts(&dir.0).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].drive, "W:");
    assert_eq!(records[0].remote_name, outcome.url);
    let drives = svc.list_drives().unwrap();
    assert_eq!(drives.len(), 1);
    assert!(drives[0].managed);
    assert_eq!(drives[0].mode, MountMode::WebClient);
    assert_eq!(drives[0].remote_name, outcome.url);
    assert_eq!(drives[0].capacity, outcome.capacity);
}

#[test]
fn webclient_connect_failure_does_not_try_winfsp_or_write_ledger() {
    let (svc, dir, wnet, fs) = service("webclient-fail");
    wnet.occupy_local("W:");
    let err = svc.mount_v2(&request(MountMode::WebClient)).unwrap_err();
    assert_eq!(err.code, ErrorCode::DriveInUse);
    assert!(fs.state().mount_calls.is_empty());
    assert!(wnet.state().connect_calls.is_empty());
    assert!(!state::mounts_path(&dir.0).exists());
    let report = svc.shutdown().unwrap();
    assert!(report.is_clean());
    assert!(report.unmounted.is_empty());
    assert!(wnet.state().disconnect_calls.is_empty());
}

#[test]
fn unmount_v2_prefers_owned_fs_disk_without_touching_wnet_or_mounts() {
    let (svc, dir, wnet, fs) = service("unmount-winfs");
    svc.mount_v2(&request(MountMode::WinFsp)).unwrap();
    let w_before = wnet.state().disconnect_calls.clone();
    let outcome = svc.unmount_v2(DriveLetter::parse("W").unwrap()).unwrap();
    assert_eq!(outcome.mode, MountMode::WinFsp);
    assert_eq!(outcome.drive.to_string(), "W:");
    assert_eq!(fs.state().unmount_calls, vec![dd("W:")]);
    assert_eq!(wnet.state().disconnect_calls, w_before);
    assert!(wnet.state().remove_calls.is_empty());
    assert!(!state::mounts_path(&dir.0).exists());
    assert!(fs.state().disks.is_empty());
    // 已卸载后再次是本进程不可见盘符：不存在 → NOT_CONNECTED。
    assert_eq!(
        svc.unmount_v2(DriveLetter::parse("W").unwrap())
            .unwrap_err()
            .code,
        ErrorCode::NotConnected
    );
}

#[test]
fn unmount_v2_fs_failure_keeps_entry_for_retry_and_maps_error() {
    let (svc, _dir, wnet, fs) = service("unmount-fs-fail");
    svc.mount_v2(&request(MountMode::WinFsp)).unwrap();
    fs.state().fail_unmount.push(dd("W:"));
    let err = svc
        .unmount_v2(DriveLetter::parse("W").unwrap())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::UnmountFailed);
    assert_eq!(err.win32_code, Some(32));
    assert!(fs.state().disks.contains_key(&dd("W:")));
    assert!(wnet.state().disconnect_calls.is_empty());
    // 重试成功并回收。
    fs.state().fail_unmount.clear();
    let ok = svc.unmount_v2(DriveLetter::parse("W").unwrap()).unwrap();
    assert_eq!(ok.mode, MountMode::WinFsp);
    assert_eq!(fs.state().unmount_calls.len(), 2);
}

#[test]
fn unmount_v2_failed_fs_entry_is_reclaimed_without_stopping_foreign_volume() {
    let (svc, _dir, wnet, fs) = service("unmount-fs-failed");
    fs.insert_disk(
        "W:",
        "https://dav.example.test/webdav",
        VirtualDiskState::Failed,
        capacity_1g(),
    );
    let outcome = svc.unmount_v2(DriveLetter::parse("W").unwrap()).unwrap();
    assert_eq!(outcome.mode, MountMode::WinFsp);
    assert_eq!(fs.state().unmount_calls, vec![dd("W:")]);
    assert!(fs.state().disks.is_empty());
    assert!(wnet.state().disconnect_calls.is_empty());
    assert!(
        svc.list_drives().unwrap().is_empty(),
        "Failed entries are not listed as mounted"
    );
}

#[test]
fn unmount_v2_webclient_owned_map_succeeds_and_removes_record() {
    let (svc, dir, wnet, fs) = service("unmount-webclient");
    svc.mount_v2(&request(MountMode::WebClient)).unwrap();
    let outcome = svc.unmount_v2(DriveLetter::parse("W").unwrap()).unwrap();
    assert_eq!(outcome.mode, MountMode::WebClient);
    {
        let w = wnet.state();
        assert_eq!(w.remove_calls, vec![DriveLetter::parse("W").unwrap()]);
        assert_eq!(w.disconnect_calls, vec![DriveLetter::parse("W").unwrap()]);
        assert!(w.connections.is_empty());
    }
    assert!(fs.state().unmount_calls.is_empty());
    assert!(state::load_mounts(&dir.0).unwrap().is_empty());
}

#[test]
fn unmount_v2_refuses_external_mappings_and_foreign_local_volumes() {
    let (svc, dir, wnet, fs) = service("unmount-unmanaged");
    wnet.add_external("X:", "SMB-external-share");
    let err = svc
        .unmount_v2(DriveLetter::parse("X").unwrap())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotManaged);
    assert!(wnet.state().disconnect_calls.is_empty());
    assert!(wnet.state().remove_calls.is_empty());
    assert!(fs.state().unmount_calls.is_empty());
    assert!(fs.state().mount_calls.is_empty());
    // 无 WNet 连接但存在本地卷（例如其他进程的 WinFsp 盘）：NOT_MANAGED，不清理快捷方式/记录。
    wnet.occupy_local("D:");
    let err = svc
        .unmount_v2(DriveLetter::parse("D").unwrap())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotManaged);
    assert!(err.message.contains("Ctrl+C"), "{}", err.message);
    assert!(wnet.state().remove_calls.is_empty());
    assert!(wnet.state().disconnect_calls.is_empty());
    assert!(fs.state().unmount_calls.is_empty());
    assert!(!state::mounts_path(&dir.0).exists());
}

#[test]
fn list_drives_merges_fs_and_wnet_sorted_with_managed_flags_and_costs() {
    let (svc, dir, wnet, fs) = service("list-merge");
    fs.insert_disk(
        "X:",
        "https://fs.example.test/dav",
        VirtualDiskState::Mounted,
        capacity_1g(),
    );
    fs.insert_disk(
        "Y:",
        "https://failed.example.test/dav",
        VirtualDiskState::Failed,
        capacity_1g(),
    );
    wnet.add_external("Z:", "SMB-external-share");
    wnet.add_external("V:", "https://wnet.example.test/dav");
    state::save_mounts(
        &dir.0,
        &[crate::state::MountRecord {
            drive: "V:".to_owned(),
            remote_name: "https://wnet.example.test/dav".to_owned(),
        }],
    )
    .unwrap();
    let drives = svc.list_drives().unwrap();
    let summary: Vec<(String, MountMode, bool)> = drives
        .iter()
        .map(|d| (d.drive.to_string(), d.mode, d.managed))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("V:".to_owned(), MountMode::WebClient, true),
            ("X:".to_owned(), MountMode::WinFsp, true),
            ("Z:".to_owned(), MountMode::WebClient, false),
        ]
    );
    assert_eq!(
        drives[0].capacity.display_text(),
        "容量未知（WebClient 兼容模式不读取服务端配额）"
    );
    assert_eq!(drives[1].capacity, capacity_1g());
    assert_eq!(
        drives[2].capacity.display_text(),
        "容量未知（WebClient 兼容模式不读取服务端配额）"
    );
    assert!(fs.state().refresh_calls.contains(&dd("X:")));
    // 只读：不调用任何挂载/卸载/断开，不改写 mounts.json。
    assert!(fs.state().unmount_calls.is_empty());
    assert!(wnet.state().disconnect_calls.is_empty());
    assert_eq!(state::load_mounts(&dir.0).unwrap().len(), 1);
}

#[test]
fn shutdown_unmounts_only_own_fs_and_ledger_webclient_then_retries_failures() {
    let (svc, dir, wnet, fs) = service("shutdown");
    // 外部映射和一个由 v1 mount 建立但不在 v2 ledger 的映射必须保持不动。
    wnet.add_external("Z:", "SMB-external-share");
    let v1 = crate::service::MountRequest {
        url: "https://legacy.example.test/dav".to_owned(),
        drive: Some(DriveLetter::parse("Y").unwrap()),
        username: "legacy".to_owned(),
        password: crate::secret::PasswordSource::Inline(SecretString::new("pw")),
        allow_http: false,
    };
    svc.mount(&v1).unwrap();
    // 本实例 v2：两个 WinFsp 盘 + 一个 WebClient 托管盘。
    let mut req_x = request(MountMode::WinFsp);
    req_x.drive = Some(DriveLetter::parse("X").unwrap());
    let mut req_w2 = request(MountMode::WinFsp);
    req_w2.drive = Some(DriveLetter::parse("W").unwrap());
    svc.mount_v2(&req_x).unwrap();
    svc.mount_v2(&req_w2).unwrap();
    let mut req_v = request(MountMode::WebClient);
    req_v.drive = Some(DriveLetter::parse("V").unwrap());
    svc.mount_v2(&req_v).unwrap();

    // 第一轮：W: 的 WinFsp 停止失败；X: 成功；V: WebClient 成功；Y: 旧 v1 映射不属于本实例不得断开。
    fs.state().fail_unmount.push(dd("W:"));
    let outcome = svc.shutdown().unwrap();
    assert!(!outcome.is_clean());
    assert_eq!(
        outcome.unmounted,
        vec![
            crate::service::UnmountOutcomeV2 {
                drive: DriveLetter::parse("X").unwrap(),
                mode: MountMode::WinFsp
            },
            crate::service::UnmountOutcomeV2 {
                drive: DriveLetter::parse("V").unwrap(),
                mode: MountMode::WebClient
            },
        ]
    );
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].drive.to_string(), "W:");
    assert_eq!(outcome.failed[0].mode, MountMode::WinFsp);
    assert_eq!(outcome.failed[0].error.code, ErrorCode::UnmountFailed);
    {
        let w = wnet.state();
        assert_eq!(
            w.disconnect_calls,
            vec![DriveLetter::parse("V").unwrap()],
            "only own WebClient ledger entry is disconnected"
        );
        assert!(
            w.connections
                .contains_key(&DriveLetter::parse("Y").unwrap()),
            "v1 mapping not in v2 ledger must survive shutdown"
        );
        assert!(
            w.connections
                .contains_key(&DriveLetter::parse("Z").unwrap()),
            "external mapping must survive shutdown"
        );
    }
    // V: 记录移除；Y: 旧记录保留。
    let records = state::load_mounts(&dir.0).unwrap();
    let drives: Vec<&str> = records.iter().map(|r| r.drive.as_str()).collect();
    assert_eq!(drives, vec!["Y:"]);
    // 重试：W: 恢复后成功；已无挂载的再次调用为空且 clean；旧 v1/外部仍不被触碰。
    fs.state().fail_unmount.clear();
    let retry = svc.shutdown().unwrap();
    assert!(retry.is_clean());
    assert_eq!(
        retry.unmounted,
        vec![crate::service::UnmountOutcomeV2 {
            drive: DriveLetter::parse("W").unwrap(),
            mode: MountMode::WinFsp
        }]
    );
    assert!(fs.state().disks.is_empty());
    let again = svc.shutdown().unwrap();
    assert!(again.is_clean() && again.unmounted.is_empty());
    let w = wnet.state();
    assert!(w
        .connections
        .contains_key(&DriveLetter::parse("Y").unwrap()));
    assert!(w
        .connections
        .contains_key(&DriveLetter::parse("Z").unwrap()));
    assert_eq!(w.disconnect_calls.len(), 1);
}

#[test]
fn shutdown_failed_webclient_disconnect_keeps_record_and_ledger_for_retry() {
    let (svc, dir, wnet, _fs) = service("shutdown-webclient-fail");
    svc.mount_v2(&request(MountMode::WebClient)).unwrap();
    wnet.state().fail_disconnect = true;
    let outcome = svc.shutdown().unwrap();
    assert!(!outcome.is_clean());
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].mode, MountMode::WebClient);
    assert_eq!(outcome.failed[0].error.code, ErrorCode::UnmountFailed);
    // 失败保留记录且尽力恢复入口（publish 在失败后被再次调用）。
    assert_eq!(state::load_mounts(&dir.0).unwrap().len(), 1);
    let publishes = wnet.state().publish_calls.len();
    assert_eq!(publishes, 2, "initial publish + rollback restore");
    // 重试成功，记录清除，入口只移除一次（第二次不会对已卸载的映射重复调用）。
    wnet.state().fail_disconnect = false;
    let retry = svc.shutdown().unwrap();
    assert!(retry.is_clean());
    assert_eq!(retry.unmounted.len(), 1);
    assert!(state::load_mounts(&dir.0).unwrap().is_empty());
    let total_disconnect_attempts = wnet.state().disconnect_calls.len();
    let third = svc.shutdown().unwrap();
    assert!(third.is_clean() && third.unmounted.is_empty());
    assert_eq!(
        wnet.state().disconnect_calls.len(),
        total_disconnect_attempts
    );
}

#[test]
fn shutdown_corrupt_mounts_fails_owned_webclient_without_disconnect_and_keeps_record_file() {
    let (svc, dir, wnet, _fs) = service("shutdown-corrupt");
    svc.mount_v2(&request(MountMode::WebClient)).unwrap();
    let path = state::mounts_path(&dir.0);
    std::fs::write(&path, b"{not json").unwrap();
    let outcome = svc.shutdown().unwrap();
    assert!(!outcome.is_clean());
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].error.code, ErrorCode::ConfigCorrupt);
    assert!(wnet.state().disconnect_calls.is_empty());
    assert!(wnet.state().remove_calls.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), b"{not json");
}

#[test]
fn v1_mount_and_unmount_keep_original_semantics_and_do_not_touch_fs_or_ledger() {
    let (svc, dir, wnet, fs) = service("v1-frozen");
    let req = crate::service::MountRequest {
        url: "https://v1.example.test/dav".to_owned(),
        drive: Some(DriveLetter::parse("W").unwrap()),
        username: "bob".to_owned(),
        password: crate::secret::PasswordSource::Inline(SecretString::new("pw")),
        allow_http: false,
    };
    let mounted = svc.mount(&req).unwrap();
    assert_eq!(mounted.drive.to_string(), "W:");
    assert!(fs.state().mount_calls.is_empty());
    assert_eq!(state::load_mounts(&dir.0).unwrap().len(), 1);
    // v1 mount 不入 v2 ledger：shutdown 不卸载它。
    let report = svc.shutdown().unwrap();
    assert!(report.is_clean() && report.unmounted.is_empty());
    assert!(wnet.state().disconnect_calls.is_empty());
    // 旧 list_network_drives 不包含 WinFsp 项；自有 v1 记录仍 managed。
    let listed: Vec<NetworkDrive> = svc.list_network_drives().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].managed);
    let unmounted = svc.unmount(DriveLetter::parse("W").unwrap()).unwrap();
    assert_eq!(unmounted.drive.to_string(), "W:");
    assert_eq!(wnet.state().disconnect_calls.len(), 1);
    assert!(state::load_mounts(&dir.0).unwrap().is_empty());
    assert!(fs.state().unmount_calls.is_empty());
}

#[test]
fn v1_mount_saved_password_validation_errors_unchanged_in_v2_paths() {
    let (svc, dir, wnet, fs) = service("saved-errors");
    let mut req = request(MountMode::WinFsp);
    req.password = crate::secret::PasswordSource::Saved {
        profile_id: "p_0123456789abcdef".to_owned(),
    };
    let err = svc.mount_v2(&req).unwrap_err();
    assert_eq!(err.code, ErrorCode::ProfileNotFound);
    req.mode = MountMode::WebClient;
    let err = svc.mount_v2(&req).unwrap_err();
    assert_eq!(err.code, ErrorCode::ProfileNotFound);
    assert!(fs.state().mount_calls.is_empty());
    assert!(wnet.state().connect_calls.is_empty());
    assert!(!state::mounts_path(&dir.0).exists());
}

#[test]
fn shutdown_fs_failure_keeps_entry_and_repeated_shutdown_stays_nonclean_until_retry_succeeds() {
    let (svc, _dir, _wnet, fs) = service("shutdown-fs-retain-repeat");
    svc.mount_v2(&request(MountMode::WinFsp)).unwrap();
    fs.state().fail_unmount.push(dd("W:"));

    // 第一次停止失败：非 clean，后端项保留。
    let first = svc.shutdown().unwrap();
    assert!(!first.is_clean());
    assert_eq!(first.failed.len(), 1);
    assert_eq!(first.failed[0].drive.to_string(), "W:");
    assert_eq!(first.failed[0].mode, MountMode::WinFsp);
    assert_eq!(first.failed[0].error.code, ErrorCode::UnmountFailed);
    assert!(fs.state().disks.contains_key(&dd("W:")));

    // 故障持续时第二次 shutdown 仍必须报告同一失败项，不能因为“上次已尝试”就误判 clean。
    let second = svc.shutdown().unwrap();
    assert!(!second.is_clean());
    assert!(second.unmounted.is_empty());
    assert_eq!(second.failed.len(), 1);
    assert_eq!(second.failed[0].drive.to_string(), "W:");
    assert_eq!(second.failed[0].error.code, ErrorCode::UnmountFailed);
    assert!(fs.state().disks.contains_key(&dd("W:")));
    assert_eq!(fs.state().unmount_calls, vec![dd("W:"), dd("W:")]);

    // 故障恢复后重试才成功：仅此时清账并报告该盘已卸载。
    fs.state().fail_unmount.clear();
    let retry = svc.shutdown().unwrap();
    assert!(retry.is_clean());
    assert_eq!(retry.failed.len(), 0);
    assert_eq!(
        retry.unmounted,
        vec![crate::service::UnmountOutcomeV2 {
            drive: DriveLetter::parse("W").unwrap(),
            mode: MountMode::WinFsp,
        }]
    );
    assert!(fs.state().disks.is_empty());
    let after = svc.shutdown().unwrap();
    assert!(after.is_clean() && after.unmounted.is_empty());
}

#[test]
fn shutdown_checks_winfsp_ledger_and_stays_nonclean_if_backend_ownership_is_missing() {
    let (svc, _dir, _wnet, fs) = service("shutdown-fs-ledger-orphan");
    svc.mount_v2(&request(MountMode::WinFsp)).unwrap();
    // 模拟异常后端丢失所有权项（旧 manager 的缺陷）：core ledger 仍记录 W: 为 WinFsp，后端 list/status 已无该项。
    let removed = fs.state().disks.remove(&dd("W:"));
    assert!(removed.is_some());

    for attempt in 1..=2 {
        let outcome = svc.shutdown().unwrap();
        assert!(
            !outcome.is_clean(),
            "第 {attempt} 次 shutdown 不得误报 clean"
        );
        assert!(outcome.unmounted.is_empty());
        assert_eq!(outcome.failed.len(), 1);
        assert_eq!(outcome.failed[0].drive.to_string(), "W:");
        assert_eq!(outcome.failed[0].mode, MountMode::WinFsp);
        assert_eq!(outcome.failed[0].error.code, ErrorCode::UnmountFailed);
        assert!(outcome.failed[0].error.message.contains("账本"));
        assert!(
            fs.state().unmount_calls.is_empty(),
            "后端无所有权记录时不得尝试停止/卸载表外盘符"
        );
    }
    assert!(
        fs.state().unmount_calls.is_empty(),
        "重复 shutdown 仍应只核验账本并保留失败，不触碰外部卷"
    );
}

#[test]
fn multiple_winfsp_disks_mount_simultaneously_and_unmount_independently() {
    let (svc, _dir, wnet, fs) = service("multi-disk-coexist");
    let mut first = request(MountMode::WinFsp);
    first.url = "https://dav.example.test/team-a".to_owned();
    first.drive = Some(DriveLetter::parse("W").unwrap());
    let first_out = svc.mount_v2(&first).unwrap();
    assert_eq!(first_out.drive.to_string(), "W:");

    // 第二个盘使用自动盘符：必须避开已挂载的 W:，而不是把 W: 替换或要求先断开第一个盘。
    let mut second = request(MountMode::WinFsp);
    second.url = "https://dav.example.test/team-b".to_owned();
    second.username = "bob".to_owned();
    second.drive = None;
    let second_out = svc.mount_v2(&second).unwrap();
    assert_ne!(second_out.drive, first_out.drive);
    assert_eq!(second_out.drive.to_string(), "Z:");

    let drives = svc.list_drives().unwrap();
    assert_eq!(
        drives
            .iter()
            .map(|d| d.drive.to_string())
            .collect::<Vec<_>>(),
        vec!["W:", "Z:"]
    );
    assert!(drives
        .iter()
        .all(|d| d.managed && d.mode == MountMode::WinFsp));
    assert_eq!(
        drives
            .iter()
            .map(|d| d.remote_name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "https://dav.example.test/team-a",
            "https://dav.example.test/team-b"
        ]
    );
    assert!(
        wnet.state().connect_calls.is_empty(),
        "WinFsp 多盘不得写入 WNet"
    );

    // 再次显式占用 W: 必须失败，并且不能影响已经挂载的两个盘。
    let duplicate = svc.mount_v2(&first).unwrap_err();
    assert_eq!(duplicate.code, ErrorCode::DriveInUse);
    assert_eq!(svc.list_drives().unwrap().len(), 2);

    // 卸载其中一个盘，另一个仍保持连接和归属。
    let removed = svc.unmount_v2(first_out.drive).unwrap();
    assert_eq!(removed.drive, first_out.drive);
    let remaining = svc.list_drives().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].drive, second_out.drive);
    assert!(remaining[0].managed);
    assert_eq!(remaining[0].remote_name, "https://dav.example.test/team-b");
    assert!(!fs.state().disks.contains_key(&dd("W:")));
    assert!(fs.state().disks.contains_key(&dd("Z:")));

    // 安全退出会卸载剩余的全部本实例盘符。
    let shutdown = svc.shutdown().unwrap();
    assert!(shutdown.is_clean());
    assert_eq!(shutdown.unmounted.len(), 1);
    assert_eq!(shutdown.unmounted[0].drive, second_out.drive);
    assert!(svc.list_drives().unwrap().is_empty());
}
