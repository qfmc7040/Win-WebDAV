//! 应用内 WebDAV 引擎与 WinFsp 虚拟磁盘原型（只读基础 + 有界整文件写路径）。
#![allow(dead_code)]
pub use winfsp;
pub mod dav;
pub mod manager;
pub mod tree;
pub mod vfs;

pub use dav::{CapacityReport, CapacityUnknownReason};
pub use manager::{
    winfsp_availability, DiskDrive, FsError, FsErrorKind, FsResult, VirtualDiskInfo,
    VirtualDiskManager, VirtualDiskOptions, VirtualDiskState, VirtualUnmountOutcome,
    WinFspAvailability, WinFspUnavailableReason,
};

pub fn binding_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
