<div align="center">

<img src="resources/icon.png" alt="Open DrawChemistry" width="112">

# Open DrawChemistry

**構造式を描く。ChemDraw のファイルを開く。名前をつけ、解析し、3D で組み立てる。無料のオープンソース。**

[![Website](https://img.shields.io/badge/website-open__draw__chemistry-7c5cff?logo=googlechrome&logoColor=white)](https://indigocarmine.github.io/open_draw_chemistry-site/)
[![CI](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml/badge.svg)](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IndigoCarmine/open_draw_chemistry?color=7c5cff)](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)
![Rust](https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust)

**[🌐 ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)** · [English](README.md) · [ダウンロード](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest) · [機能の一覧](docs/FEATURES_ja.md) · [キー操作の一覧](docs/KEYS_ja.md) · [開発ガイド](docs/DEVELOPMENT_ja.md)

</div>

---

Open DrawChemistry は、ChemDraw・ChemSketch・XDrawChem のように化学構造式や反応式を描くための
デスクトップアプリです。

- **ChemDraw のファイル（`.cdx` / `.cdxml`）をそのまま読み書き**できます。
- 構造式に **IUPAC 名**をつけ、分子式や質量をその場で計算します。
- 2D の図から **3D モデル**を作り、最適化したり、大きな集合体に組み立てたりできます。

Rust と [egui](https://github.com/emilk/egui) で作られており、Windows・macOS・Linux で動きます。

> 🌐 **はじめての方へ**：[ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)では、機能の紹介、ダウンロード、使い方のドキュメントをまとめて見られます。

<div align="center">
<img src="docs/images/analysis-panel-ja.png" alt="解析パネル：分子式・質量・同位体パターン・IUPAC 名・別名" width="420">
<br><sub>解析パネル：分子式、精密質量、同位体パターン、元素分析、IUPAC 名と別名。</sub>
</div>

## ✨ できること

| | |
|---|---|
| ✏️ **作図** | くさび・破線・太線・波線・配位などあらゆる結合、元素の選択、ChemDraw 風の右クリックメニュー、フラグメント、2D クリーンアップ、元に戻す／やり直し。反応・共鳴・逆合成などの矢印、孤立電子対やラジカル、図形、軌道、TLC プレートも描けます。SMILES の文字列も貼り付けられます（立体中心は描かれません）。フォント・色・環の塗りつぶし・影も設定できます。反応式を描くと、中間体を含めて巻き矢印を提案します（もっともらしい機構を1つ示すもので、正しさは保証しません）。［反応］→［反応式に組み立てる］で、構造を + と矢印で並べて反応表を付けられます。原料と生成物の向きもそろえます。 |
| 🎨 **デザイン** | 書式 → デザインから、スライドやグラフィカルアブストラクト向けの見た目を選べます。線の描き方・太さ・色・ラベルの書体をまとめて変えるほか、線のスタイルや色のスタイルだけを変えることもできます。右パネルのデザインタブでは、デザインの各部を細かく設定できます。 |
| 📂 **ChemDraw 互換** | `.cdx` / `.cdxml` を開いて保存。まだ表示できないオブジェクトも、保存時にそのまま残ります。新しい文書はアプリ専用の `.odchem` で保存され、図と集合体・表示状態をまとめて残します。中の図は ChemDraw で開ける CDXML ファイルです。 |
| 🏷️ **IUPAC 名** | IUPAC 2013 勧告の優先名に対応しています。E/Z・R/S、環・縮環（ナフタレン、アントラセン、インドール、キノリンなど）・スピロ・二環、無機塩も扱えます。基官能名・慣用名などの別名も一覧でき、名前はコピーしたり図に書き込んだりできます。同意すれば、構造を米国 NCI に送り、名前をオンラインでも調べられます。 |
| 🔬 **解析** | 分子式、精密質量・分子量、同位体パターン（m/z）、元素分析を、選択した構造について表示します。臨界点、沸点、25 °C の蒸気圧・液体密度・蒸発エンタルピーの推算値（官能基寄与 PC-SAFT）も表示します。 |
| 🧊 **3D** | 3D モデルを生成します（ETKDG。くさびの立体を反映し、Ph / OMe などの略号を展開）。MMFF94・MMFF94s・UFF・GAFF・GAFF2（電荷は AM1-BCC）、または半経験的量子化学法の AM1 で最適化し（MMFF と GAFF では真空のほか、水・DMSO・クロロホルムなどの溶媒も選べます。溶媒の誘電率で電荷を遮蔽し、MMFF では距離依存にもできます）、ソフトコア最適化（分子間相互作用を弱く柔らかい状態から段階的に強めて複数分子の構造を構築）、配座探索（ETKDG・ランダム二面角・モンテカルロ（メトロポリス法）。エネルギー順の一覧からクリックで適用、全配座を SDF 保存。長い探索は、速くなる場合に GPU も使用）を行い、3D で表示・編集して（高速な標準表示のほか、プレゼンテーション向けの外観・抽象的なスキーマ図・手描き風スケッチ。背景色は外観ごとの既定のほか自分で選べ、輪郭線はどの外観でも外観ごとにオン・オフできます。画像の背景は常に透明）、MOL / SDF / XYZ / PDB / MOL2 に書き出せます。 |
| 🧩 **集合体とスキャン** | モノマーから環・積層・らせん・結晶格子を組み立てます。原子の衝突を調べ、距離・角度を測れます。多次元のエネルギースキャンは rigid と relaxed の両方に対応し、集合体をソフトコア最適化して新しい 3D モデルにできます。 |
| 📝 **Office 連携**（Windows） | ChemDraw がない PC でも、Word・PowerPoint に埋め込まれた ChemDraw オブジェクトを編集できます。コピーすると、ChemDraw 互換の構造と図がクリップボードに入ります。 |
| 🌐 **11 言語** | 日本語、English、简体中文、繁體中文、한국어、Deutsch、Français、Español、Italiano、Português (Brasil)、Русский。 |

## 🚀 はじめる

**ダウンロード**：[ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)または[最新リリース](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)から、お使いの OS 用のインストーラかポータブル版を入手してください。ほかに入れるものはありません。

> macOS：まだ公証を受けていないので、初回は右クリック →「開く」で起動してください。
> Windows：インストーラがまだ署名されていないので、SmartScreen の警告が出ることがあります。

**ソースからビルド**（Rust 1.95 以上）：

```bash
cargo run -- path/to/file.cdx     # ファイルの指定は省略可
```

OS ごとの注意、パッケージの作り方、リリース、CI については **[開発ガイド](docs/DEVELOPMENT_ja.md)** を参照してください。

## 📝 Word / PowerPoint の ChemDraw オブジェクト（Windows）

**ChemDraw が入っていない PC** でも、Word や PowerPoint の文書の ChemDraw 構造式をダブルクリックすると、
このアプリのタブで開きます。保存（Ctrl+S）するかタブを閉じると、構造式と表示用の図が文書に書き戻されます。
オブジェクトは ChemDraw のオブジェクトのままなので、ChemDraw がある PC ではそのまま ChemDraw で開けます。

3D ビューも Office に貼り付けられます。3D パネルの「コピー」（または 3D ビューで `Ctrl+C`）のあと、
Word・PowerPoint・Excel に貼り付けると、表示どおり（表示スタイル・視点）のモデルが背景透過で埋め込まれます。
ダブルクリックするとこのアプリの 3D ビューで再び開き、保存するかタブを閉じると文書に反映されます。
オブジェクトの中身はモデルの MOL2 です。

設定はインストーラが現在のユーザーに対して行います（管理者権限は不要）。ChemDraw がある PC では、ChemDraw の設定は一切変更しません。手動で行う場合：

```sh
open_draw_chemistry.exe --register-ole     # 登録
open_draw_chemistry.exe --unregister-ole   # 登録したものだけを削除
```

## 📎 AcaudaOffice の ChemDraw オブジェクト（Windows / macOS / Linux）

AcaudaOffice は [acauda-embed](https://github.com/IndigoCarmine/acauda-embed) を通じて、このアプリを ChemDraw オブジェクトのエディターとして使えます。COM もレジストリも使いません。
[`installer/acauda/open-draw-chemistry.toml`](installer/acauda/open-draw-chemistry.toml) を AcaudaOffice のハンドラーフォルダー（設定 > 外部エディター > フォルダーを開く）にコピーし、`command` にインストール先のプログラムを指定してください。
すると「挿入 > オブジェクト」で新しい構造式を作れ、`.cdx` / `.cdxml` ファイルを挿入でき、オブジェクトをダブルクリックするとこのアプリのタブで開きます。編集は文書にそのまま反映され、どのオブジェクトも同じウィンドウで開きます。オブジェクトは ChemDraw のオブジェクトのままなので、ChemDraw や Word でも開けます。

## ⚠️ 既知の制限

- **エディターが扱わない ChemDraw の情報**（同位体、ラジカル、enhanced stereo、query 属性）は、保存しても残りますが、表示も編集もできません。編集によって正しくなくなった情報は消えます。
- **コード署名がありません。** Windows ではインストーラに SmartScreen の警告が出ることがあります。macOS では公証を受けていないので、初回は右クリック →「開く」で起動してください。
- **macOS：** `.odchem` ファイルをダブルクリックしてもアプリで開きません。ファイル → 開く、またはウィンドウへのドロップで開いてください。
- **翻訳：** 英語と日本語以外は機械翻訳で、まだネイティブの確認を受けていません。修正を歓迎します。
- **Word / PowerPoint との連携**は Windows だけです（AcaudaOffice はどの OS でも使えます）。

## 🧱 使っているもの

- [chembuider-rs](https://github.com/IndigoCarmine/chembuider-rs)：構造式エディタのウィジェット、SMILES、IUPAC 命名、解析パネル
- [cdx_file_rs](https://github.com/IndigoCarmine/cdx_file_rs)：ChemDraw ファイルの読み書き
- [molecule_optimizer_rs](https://github.com/IndigoCarmine/molecule_optimizer_rs)：純 Rust の分子力学と半経験的量子化学計算（RDKit から移植した UFF・MMFF94・ETKDG、AM1-BCC 電荷を使う GAFF、AM1。3D 生成、最適化、スキャン、3D ファイルの読み込み）
- [moleucle_3dview_rs](https://github.com/IndigoCarmine/moleucle_3dview_rs)：3D ビューア（wgpu で描画）
- [acauda-embed](https://github.com/IndigoCarmine/acauda-embed)：AcaudaOffice の埋め込みオブジェクト（COM を使わない）
- [egui](https://github.com/emilk/egui)：UI
- [winit](https://github.com/IndigoCarmine/winit) と [egui-winit](https://github.com/IndigoCarmine/egui-winit) のフォーク：Wayland でのネイティブなドラッグ＆ドロップ
- [feos](https://github.com/feos-org/feos)：物性推算の PC-SAFT 状態方程式と、Sauer, Stavrou & Gross（*Ind. Eng. Chem. Res.* 2014, 53, 14854、[doi:10.1021/ie502203w](https://doi.org/10.1021/ie502203w)）の官能基パラメーター

## 📄 ライセンス

AGPL-3.0-or-later です。[LICENSE](LICENSE) を参照してください。
