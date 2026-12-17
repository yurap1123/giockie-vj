// 映像・データの中身（画面には直接出さない）
pub mod gpu; // GPU の部品（BlendPass 2→1 / EffectPass 1→1 / GeneratorPass 0→1）
pub mod isf; // ISF / Shadertoy の GLSL シェーダーを読んで GPU で描ける形にする
pub mod player; // 動画の再生（ffmpeg）
pub mod project; // 保存・ファイル管理
pub mod recorder; // 動画出力（出力の録画 → 範囲を選んで動画ファイルに書き出す）
pub mod render; // GPU 合成
pub mod settings; // 環境設定（settings.json）の読み書き
pub mod shader_lib; // [FX] のシェーダー置き場を探す・サムネイルを別スレッドで作る
pub mod types; // 共有する型（プロジェクト・トラック・エフェクトなど）
