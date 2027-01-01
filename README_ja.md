<div align="center">

<img src="resources/icon.png" alt="Open DrawChemistry" width="112">

# Open DrawChemistry

**分子集合体のための分子モデリングと、手軽な計算を一つに。<br>分子を描き、積み重ね、何がそれをつなぎとめているかを見る。**

[![Website](https://img.shields.io/badge/website-open__draw__chemistry-7c5cff?logo=googlechrome&logoColor=white)](https://indigocarmine.github.io/open_draw_chemistry-site/)
[![CI](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml/badge.svg)](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IndigoCarmine/open_draw_chemistry?color=7c5cff)](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)

**[🌐 ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)** · [English](README.md) · [ダウンロード](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest) · [機能の一覧](docs/FEATURES_ja.md) · [キー操作の一覧](docs/KEYS_ja.md) · [開発ガイド](docs/DEVELOPMENT_ja.md)

</div>

---

Open DrawChemistry は、**集まってはたらく分子**を扱う人のためのデスクトップアプリです。超分子ポリマー、
水素結合でできた環、π スタック、らせん、結晶などを対象にしています。ChemDraw のように単量体を描き、
3D モデルにし、並べて集合体を組み立て、並び方によってエネルギーがどう変わるかを見積もれます。
作業は 1 つのウィンドウと 1 つのファイルにまとまり、計算は手元の PC で行います。

本格的な計算の**前段階**で使うことを想定しています。思いついた構造を試す、その並び方に無理がないか確かめる、
分子動力学や量子化学計算の初期構造を作る、論文や発表の図を作る、といった場面です。

<div align="center">
<img src="docs/images/assembly-ja.png" alt="ベンゼン-1,3,5-トリカルボキサミド 10 分子のらせん積層。水素結合と π スタッキングが表示され、右に組み立て用のパネルがある" width="860">
<br><sub>ベンゼン-1,3,5-トリカルボキサミド（BTA）10 分子のらせん。単量体 1 つと手順 1 つで組めます。水素結合（青）と π スタッキング（黄）は、組み立てながら自動で見つかります。ファイル：<a href="docs/samples/bta-helix.odasm">bta-helix.odasm</a></sub>
</div>

## 構造式から集合体まで

### 1. 単量体を描く

<img src="docs/images/drawing-ja.png" alt="2D で描いた BTA の単量体。デザインタブを開いている" width="640">

各種の結合、環、略号、反応式、巻き矢印、反応表まで描ける構造式エディターです。
**ChemDraw のファイル（`.cdx` / `.cdxml`）を開いたり保存したり**でき、SMILES も貼り付けられます。
描かずに、MOL・SDF・MOL2・PDB・XYZ のファイルから始めることもできます。

### 2. 3D にする

くさび結合で示した立体化学を反映した 3D モデルを、1 クリックで作ります。最適化のほか、距離・角度・二面角を
指定して固定したり、配座を探索したりできます。見つかった配座は、クリックするとモデルに適用されます。

### 3. 集合体を組み立てる

並べ方を「手順」として重ねます。手順はいつでも直せます。ねじれを変えると、集合体全体が連動して変わります。

| 手順 | 作れるもの |
|---|---|
| **環状** | 大環状の集合体、ロゼット（個数・半径・傾き） |
| **積層・らせん** | カラム、らせん（層間距離・ねじれ・ずれ） |
| **配列** | 列、シート（間隔と回転は自由） |
| **結晶** | 格子定数と空間群から作る結晶 |
| **移動・回転**、**円弧** | 全体を動かす、円弧に沿って曲げる |

手順は組み合わせられます。「環状」のあとに「積層・らせん」を重ねれば、ナノチューブになります。
手順で並べる単量体は 1 種類です。ほかの単量体も含めて、1 分子ずつ手動で追加することもできます。水素結合、π スタッキング、近すぎる原子は、その場で表示されます。

### 4. エネルギーで確かめる

<img src="docs/images/scan-ja.png" alt="積み重ねた BTA 2 分子の、ねじれと層間距離に対するエネルギーの図。最小の点に印がある" width="860">

**パラメータスキャン**で、集合体の好きな数値を変えながらエネルギーを調べられます。図は BTA 2 分子を回しながら引き離した例です。
1189 点のうち最も低いのは、ねじれ 57°、層間距離 3.7 Å でした（MMFF94、真空）。点をクリックすると、その並び方が集合体に適用されます。

<img src="docs/images/dimer-ja.png" alt="BTA の２量体探索。最も安定な組は、3 本の水素結合で積み重なっている" width="860">

2 分子がどう向き合うか見当がつかないときは、**２量体の探索**を使います。図の例では、ランダムな配置から始めて、
3 本の水素結合で積み重なった組が自動で見つかりました。

### 5. 図にする、次の計算へ渡す

<img src="docs/images/looks.png" alt="同じ水素結合ナノチューブを、標準・ペーパー・スキーマ図の外観で表示したもの" width="860">

同じ[イソフタル酸のナノチューブ](docs/samples/isophthalic-nanotube.odasm)を、9 種類のうち 3 つの外観で表示したものです。
背景が透明な画像として保存できます。座標は PDB・MOL2・XYZ、結晶なら CIF でも書き出せるので、ほかのプログラムで作業を続けられます。

## 計算できること

| | |
|---|---|
| **力場** | MMFF94、MMFF94s、UFF、GAFF、GAFF2（電荷は AM1-BCC）。真空のほか、溶媒の誘電率に応じて電荷を弱めることもできます（UFF を除く） |
| **半経験的計算** | AM1（気相） |
| **配座探索** | ETKDG、ランダム二面角、モンテカルロ。長い探索では GPU も使えます |
| **２量体探索** | 同じ分子同士、または異なる 2 分子の組を、ベイスンホッピングで探索。分子は剛体でも柔軟でもよく、結合エネルギーと相互作用エネルギーが得られます |
| **パラメータスキャン** | 距離・角度・二面角・集合体の数値を、いくつでも組み合わせて走査。ほかの部分は固定も緩和もでき、CSV に保存できます |
| **ソフトコア最適化** | 分子間の力を少しずつ強めながら、複数の分子をまとめて緩和 |
| **物性など** | 分子式、精密質量、同位体パターン、元素分析、IUPAC 名、SMILES。沸点・密度・蒸気圧の推算値 |

> **数値の位置づけ。** 並び方を比べ、次に詳しく調べる候補を選ぶための、手早い見積もりです。分子動力学、DFT、
> 自由エネルギーの計算はできません。結晶は周期系ではなく、有限の塊として計算します。結論は、対象に合った方法で確かめてください。

## そのほかの特長

- **1 つのファイルにまとまる。** `.odchem` に、図、3D モデル、集合体、計算結果を一緒に保存します。
- **ChemDraw と Office。** エディターが表示できない ChemDraw のオブジェクトも、保存時に残ります。Windows では、Word・PowerPoint の ChemDraw オブジェクトを [ChemDraw なしで編集](#-word--powerpoint-の-chemdraw-オブジェクトwindows)できます。
- **デザイン。** 論文向けの標準的なものから鉛筆やチョーク風まで、スライドやグラフィカルアブストラクト用の見た目を選べます。
- **11 言語。** 日本語、English、简体中文、繁體中文、한국어、Deutsch、Français、Español、Italiano、Português (Brasil)、Русский。
- **無料のオープンソース。** Windows・macOS・Linux で同じように使えます。

## 🚀 はじめる

**ダウンロード**：[ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)または[最新リリース](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)から、お使いの OS 用のインストーラかポータブル版を入手してください。ほかにインストールするものはありません。

> macOS：まだ公証を受けていないので、初回は右クリック →「開く」で起動してください。
> Windows：インストーラがまだ署名されていないので、SmartScreen の警告が出ることがあります。

**最初の集合体を作る**

1. 分子を描くか、3D のファイルを開きます。
2. 描いた場合は、「3D」▸「2D から 3D を生成」を選びます。
3. 「3D」▸「分子集合体を作成」を選び、「積層・らせん」や「環状」の手順を足します。
4. 数値を変えて形を整えます。「パラメータスキャン…」で、エネルギーの低い値を探すこともできます。

**ソースからビルド**（Rust 1.95 以上）：

```bash
cargo run -- path/to/file.cdx     # ファイルの指定は省略可
```

OS ごとの注意、パッケージの作り方、リリース、CI については **[開発ガイド](docs/DEVELOPMENT_ja.md)** を参照してください。

## 📝 Word / PowerPoint の ChemDraw オブジェクト（Windows）

**ChemDraw が入っていない PC** でも、Word や PowerPoint の文書の ChemDraw 構造式をダブルクリックすると、
このアプリのタブで開きます。保存（Ctrl+S）するかタブを閉じると、構造式と表示用の図が文書に書き戻されます。
オブジェクトは ChemDraw のオブジェクトのままなので、ChemDraw がある PC ではそのまま ChemDraw で開けます。

3D ビューも Office に貼り付けられます。「編集」▸「コピー」（または 3D ビューで `Ctrl+C`）のあと、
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
