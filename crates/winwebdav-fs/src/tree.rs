//! WebDAV PROPFIND 结果到虚拟盘路径模型的无状态映射（后续供 WinFsp 回调查询）。
use crate::dav::{DavEntry, DavListing};
use std::collections::BTreeMap;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualNode {
    pub name: String,
    pub is_dir: bool,
    pub len: u64,
    pub modified: String,
    pub href: String,
}

#[derive(Debug)]
pub struct DavTree {
    base: Url,
    nodes: BTreeMap<String, VirtualNode>,
}

fn decode_segment(seg: &str) -> Result<String, String> {
    let b = seg.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&seg[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
            return Err("非法百分号转义".into());
        }
        out.push(b[i]);
        i += 1;
    }
    let s = String::from_utf8(out).map_err(|_| "非 UTF-8 路径".to_string())?;
    if s.is_empty()
        || s == "."
        || s == ".."
        || s.contains('/')
        || s.contains('\\')
        || s.contains('\0')
    {
        return Err("非法路径段".into());
    }
    Ok(s)
}

impl DavTree {
    pub fn new(base: &Url) -> Self {
        Self {
            base: base.clone(),
            nodes: BTreeMap::new(),
        }
    }
    /// 把 PROPFIND 的 href 映射为虚拟盘内的规范路径（以 / 开头，根为 "/"）。
    pub fn virtual_path(&self, href: &str) -> Result<String, String> {
        if href.split(['/', '\\']).any(|seg| seg == "." || seg == "..") {
            return Err("拒绝点段路径".into());
        }
        let u = self.base.join(href).map_err(|e| e.to_string())?;
        if u.host_str() != self.base.host_str()
            || u.port_or_known_default() != self.base.port_or_known_default()
            || u.scheme() != self.base.scheme()
        {
            return Err("href 非同源".into());
        }
        let base_path = self.base.path();
        let rest = u
            .path()
            .strip_prefix(base_path)
            .ok_or_else(|| "href 不在挂载路径下".to_string())?;
        let mut parts = vec![String::new()]; // 根键 "/"
        for seg in rest.split('/').filter(|s| !s.is_empty()) {
            parts.push(decode_segment(seg)?);
        }
        Ok(if parts.len() == 1 {
            "/".into()
        } else {
            format!("/{}", parts[1..].join("/"))
        })
    }
    pub fn load(&mut self, listing: &DavListing) -> Result<(), String> {
        for e in &listing.entries {
            self.insert(e)?;
        }
        Ok(())
    }
    pub fn insert(&mut self, e: &DavEntry) -> Result<(), String> {
        let path = self.virtual_path(&e.href)?;
        let name = if path == "/" {
            "root".to_owned()
        } else {
            path.rsplit('/').next().unwrap_or("").to_owned()
        };
        if path != "/" && name.is_empty() {
            return Err("空名称".into());
        }
        self.nodes.insert(
            path,
            VirtualNode {
                name,
                is_dir: e.is_dir,
                len: e.len,
                modified: e.modified.clone(),
                href: e.href.clone(),
            },
        );
        Ok(())
    }
    pub fn get(&self, path: &str) -> Option<&VirtualNode> {
        self.nodes.get(path)
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    /// 列出直接子项（不包含自身）。
    pub fn children(&self, dir: &str) -> Vec<(&str, &VirtualNode)> {
        let prefix = if dir == "/" {
            "/".to_string()
        } else {
            format!("{dir}/")
        };
        self.nodes
            .iter()
            .filter_map(|(p, n)| {
                if p == dir || !p.starts_with(&prefix) {
                    return None;
                }
                let rest = &p[prefix.len()..];
                if rest.is_empty() || rest.contains('/') {
                    None
                } else {
                    Some((p.as_str(), n))
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dav::{DavEntry, DavListing};
    fn entry(href: &str, name: &str, is_dir: bool, len: u64) -> DavEntry {
        DavEntry {
            href: href.into(),
            name: name.into(),
            is_dir,
            len,
            modified: String::new(),
        }
    }
    #[test]
    fn maps_root_children_and_nested() {
        let base = Url::parse("https://dav.example.com/webdav/").unwrap();
        let mut t = DavTree::new(&base);
        t.load(&DavListing {
            quota: None,
            quota_reason: None,
            entries: vec![
                entry("/webdav/", "root", true, 0),
                entry("/webdav/Docs/", "Docs", true, 0),
                entry("/webdav/Docs/a%20b.txt", "a b.txt", false, 12),
                entry("/webdav/中文.txt", "中文.txt", false, 3),
                entry(
                    "https://dav.example.com/webdav/rel.bin",
                    "rel.bin",
                    false,
                    7,
                ),
            ],
        })
        .unwrap();
        assert_eq!(
            t.virtual_path("/webdav/Docs/a%20b.txt").unwrap(),
            "/Docs/a b.txt"
        );
        assert_eq!(
            t.virtual_path("https://dav.example.com/webdav/rel.bin")
                .unwrap(),
            "/rel.bin"
        );
        assert_eq!(t.len(), 5);
        assert_eq!(t.children("/").len(), 3);
        assert_eq!(t.children("/Docs").len(), 1);
        assert_eq!(t.get("/Docs/a b.txt").unwrap().len, 12);
        assert_eq!(t.get("/中文.txt").unwrap().len, 3);
    }
    #[test]
    fn rejects_traversal_cross_origin_and_outside_base() {
        let base = Url::parse("https://dav.example.com/webdav/").unwrap();
        let t = DavTree::new(&base);
        assert!(t.virtual_path("/webdav/a/../secret").is_err());
        assert!(t.virtual_path("/webdav/a%2F..%2Fsecret").is_err());
        assert!(t.virtual_path("https://evil.example/webdav/x").is_err());
        assert!(t.virtual_path("/other/x").is_err());
        assert!(t.virtual_path("/webdav/a%ZZ").is_err());
        assert!(t.virtual_path("/webdav/a%5Cb").is_err());
    }
}
