// 動いている OS を見分ける土台
//
// OS によって「取れる情報」「使える機能」が違う所は、cfg! を各所に散らさずここで判定する。
// （コンパイルできるかどうかが OS で変わるコード自体は、そのファイルで #[cfg(windows)] などを付ける）

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
    Other,
}

impl Os {
    // 今動いている OS（ビルドした OS で決まる）
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            Os::Other
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Os::Windows => "Windows",
            Os::MacOs => "macOS",
            Os::Linux => "Linux",
            Os::Other => "その他",
        }
    }

    // GPU 使用率・VRAM を出せるか（今は Windows だけ。PDH と DXGI で取っている → sysmon.rs）
    pub fn has_gpu_stats(self) -> bool {
        self == Os::Windows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_build_os() {
        let os = Os::current();
        assert_eq!(os == Os::Windows, cfg!(windows));
        assert_eq!(os.has_gpu_stats(), cfg!(windows));
    }
}
