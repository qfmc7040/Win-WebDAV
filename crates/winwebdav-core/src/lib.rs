//! WinWebDAV 核心库（winwebdav-core）。
//!
//! 本 crate 封装 Windows 挂载后端（WNet/WebClient）、当前用户 DPAPI、URL/盘符校验、配置与托管记录
//! 以及挂载编排。GUI（winwebdav-app）与 CLI（winwebdav-cli）只依赖本 crate 的公共 API，
//! 不直接调用 WNet/DPAPI，也不直接读写状态文件。
//!
//! 公共名称、签名与语义以 ADR-0001 第 8 节为准；内部模块（state、windows 等）不属于公共 API。

#![warn(missing_docs)]

mod backend;
mod drive;
mod error;
mod profile;
mod secret;
mod service;
mod state;
mod storage;
mod url;
mod v2;
#[cfg(test)]
mod v2_tests;
mod windows;

pub use backend::{BackendConnection, MountBackend, WindowsBackend};
pub use drive::{DriveLetter, DrivePreference, NetworkDrive};
pub use error::{CoreError, CoreResult, ErrorCode};
pub use profile::{ConnectionProfile, ProfileInput};
pub use secret::{PasswordSource, SecretString};
pub use service::{
    MountOutcome, MountRequest, MountWarning, UnmountOutcome, WebDavService, WinWebDavService,
};
pub use storage::{
    locate_stored_data_dir, reset_data_dir, resolve_storage, resolve_storage_in, switch_data_dir,
    StorageResolution, StorageSwitchOutcome, DEFAULT_DATA_SUBDIR, LEGACY_DATA_DIR_NAME,
    STORAGE_LOCATOR_FILE,
};
pub use url::normalize_url;
pub use v2::{
    winfsp_availability, DriveInfo, MountMode, MountOutcomeV2, MountRequestV2, ShutdownFailure,
    ShutdownOutcome, UnmountOutcomeV2, WinFspAvailability, WinFspUnavailableReason,
};
pub use winwebdav_fs::{CapacityReport, CapacityUnknownReason};

/// 应用名称（产品标识与默认数据目录名）。
pub const APP_NAME: &str = "WinWebDAV";

/// 应用版本，来自包元数据 CARGO_PKG_VERSION，不手写另一份。
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
