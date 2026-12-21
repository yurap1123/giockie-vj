// Ableton Link（テンポ同期）
//
// ableton-link-rs（pure Rust。third_party/ableton-link-rs に Windows で公式の Link とつながるよう直したコピー）を使う。
// ネットワーク上の Link セッション（Ableton Live・Serato・Rekordbox など）に参加して、テンポと拍の位置を合わせる。
// ライブラリは非同期（tokio）なので、このモジュールが小さいランタイムを持って UI スレッドから同期的に呼べるようにする。
// 最初にオンにした時に作る（一度もオンにしなければネットワークに一切出ない）
//
// ※ 同じ PC で giockie-test を2つ起動すると、片方からしか相手が見えないことがある（Windows のポート共有の都合）。
//    同じ PC の Ableton Live・Rekordbox など（公式の Link）とはつながる

use ableton_link_rs::link::BasicLink;
use tokio::runtime::Runtime;

// 1フレームぶんの Link の状態
#[derive(Debug, Clone, Copy, Default)]
pub struct LinkStatus {
    pub peers: usize,
    pub tempo: f64, // セッションの BPM
    pub beat: f64,  // セッションの拍の位置（小数）
    pub phase: f64, // 小節の中の位置 0〜quantum（quantum 4 なら 0〜4 で [1]〜[4]）
}

#[derive(Default)]
pub struct LinkEngine {
    inner: Option<(Runtime, BasicLink)>,
    error: Option<String>,
}

impl LinkEngine {
    pub fn is_enabled(&self) -> bool {
        self.inner.as_ref().is_some_and(|(_, l)| l.is_enabled())
    }

    // 作れなかった理由（ランタイムが作れないなど）
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    // オン／オフ。初めてオンにする時に Link を作る（bpm はその時のテンポ）
    pub fn set_enabled(&mut self, on: bool, bpm: f64) {
        if on == self.is_enabled() {
            return;
        }
        if on && self.inner.is_none() {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("ableton-link")
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            };
            let link = rt.block_on(BasicLink::new(bpm));
            self.inner = Some((rt, link));
        }
        if let Some((rt, link)) = &mut self.inner {
            if on {
                rt.block_on(link.enable());
            } else {
                rt.block_on(link.disable());
            }
        }
    }

    // オンなら今の状態（オフなら None）
    pub fn status(&self, quantum: f64) -> Option<LinkStatus> {
        let (_, link) = self.inner.as_ref().filter(|(_, l)| l.is_enabled())?;
        let state = link.capture_app_session_state();
        let now = link.clock().micros();
        Some(LinkStatus {
            peers: link.num_peers(),
            tempo: state.tempo(),
            beat: state.beat_at_time(now, quantum),
            phase: state.phase_at_time(now, quantum),
        })
    }

    // セッションのテンポを変える（BPM 欄・tap で変えた時。ほかの peer も追従する）
    pub fn set_tempo(&mut self, bpm: f64) {
        let Some((rt, link)) = &mut self.inner else {
            return;
        };
        if !link.is_enabled() {
            return;
        }
        let mut state = link.capture_app_session_state();
        state.set_tempo(bpm, link.clock().micros());
        rt.block_on(link.commit_app_session_state(state));
    }
}

impl Drop for LinkEngine {
    fn drop(&mut self) {
        // 抜ける時はセッションに「さよなら」を送ってから止める
        let Some((rt, mut link)) = self.inner.take() else {
            return;
        };
        if link.is_enabled() {
            rt.block_on(link.disable());
        }
        // ライブラリの後片付けは tokio のソケットを使うので、ランタイムの中で捨てる
        let guard = rt.enter();
        drop(link);
        drop(guard);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // オン → テンポを変える → 読める → オフで None（相手がいなくても動く）
    #[test]
    fn enable_set_tempo_disable() {
        let mut link = LinkEngine::default();
        assert!(link.status(4.0).is_none()); // 作る前はオフ
        link.set_enabled(true, 120.0);
        assert!(link.is_enabled());
        let st = link.status(4.0).unwrap();
        assert!((st.tempo - 120.0).abs() < 1e-6);
        assert!((0.0..4.0).contains(&st.phase));
        link.set_tempo(128.0);
        assert!((link.status(4.0).unwrap().tempo - 128.0).abs() < 1e-6);
        link.set_enabled(false, 128.0);
        assert!(link.status(4.0).is_none());
    }
}
