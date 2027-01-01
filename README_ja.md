<div align="center">

<img src="resources/icon.png" alt="Open DrawChemistry" width="112">

# Open DrawChemistry

**分子集合体のモデリングと手軽な計算ができるアプリです。<br>描いた分子を積み重ねて安定な並び方を探れます。**

[![Website](https://img.shields.io/badge/website-open__draw__chemistry-7c5cff?logo=googlechrome&logoColor=white)](https://indigocarmine.github.io/open_draw_chemistry-site/)
[![CI](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml/badge.svg)](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IndigoCarmine/open_draw_chemistry?color=7c5cff)](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)

**[🌐 ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)** · [English](README.md) · [ダウンロード](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest) · [機能の一覧](docs/FEATURES_ja.md) · [キー操作の一覧](docs/KEYS_ja.md) · [開発ガイド](docs/DEVELOPMENT_ja.md)

</div>

---

Open DrawChemistry は**分子集合体**を扱う人のためのデスクトップアプリです。超分子ポリマーや水素結合性の環状構造、π スタック、らせん、結晶などを対象としています。ChemDraw のように単量体を描いて 3D モデルに変換し、それを並べて集合体を組み立てれば、並び方によるエネルギーの違いを見積もれます。作業は 1 つのウィンドウと 1 つのファイルにまとまり、計算は手元の PC で行います。

本格的な計算の**前段階**で使うことを想定しています。思いついた構造に無理がないかを確かめたり、分子動力学や量子化学計算の初期構造を作ったり、論文や発表の図を用意したりする場面に向いています。

<div align="center">
<img src="docs/images/assembly-ja.png" alt="ベンゼン-1,3,5-トリカルボキサミド 10 分子のらせん積層。水素結合と π スタッキングが表示され、右に組み立て用のパネルがある" width="860">
<br><sub>ベンゼン-1,3,5-トリカルボキサミド（BTA）10 分子のらせんです。単量体 1 つと手順 1 つで組み立てられ、水素結合（青）と π スタッキング（黄）は自動で検出されます。<a href="docs/samples/bta-helix.odasm">bta-helix.odasm</a> をアプリで開いて試せます。</sub>
</div>

## 構造式から集合体まで

### 1. 単量体を描く

<img src="docs/images/drawing-ja.png" alt="2D で描いた BTA の単量体。デザインタブを開いている" width="640">

反応式や巻き矢印、反応表まで描ける構造式エディターです。**ChemDraw のファイル（`.cdx` / `.cdxml`）を読み書き**でき、SMILES の貼り付けにも対応しています。MOL・SDF・MOL2・PDB・XYZ のファイルから始めることもできます。

### 2. 3D にする

くさび結合の立体化学を反映した 3D モデルを 1 クリックで作成します。構造の最適化や配座探索ができ、距離・角度・二面角を指定した値に固定することもできます。見つかった配座はクリックするとモデルに適用されます。

### 3. 集合体を組み立てる

並べ方を「手順」として重ねていきます。手順は後から編集でき、たとえばねじれを変えると集合体全体が連動して変わります。

| 手順 | できること |
|---|---|
| **環状** | 個数・半径・傾きを決めて環状の集合体やロゼットを作ります |
| **積層・らせん** | 層間距離・ねじれ・ずれを決めてカラムやらせんを作ります |
| **配列** | 好きな間隔と回転で列やシートを作ります |
| **結晶** | 格子定数と空間群から結晶を作ります |
| **移動・回転** | 全体を動かしたり回したりします |
| **円弧** | 全体を円弧に沿って曲げます |

手順は組み合わせて使えます。「環状」に「積層・らせん」を重ねるとナノチューブになります。手順で並べられる単量体は 1 種類ですが、ほかの単量体も 1 分子ずつ手動で追加できます。水素結合や π スタッキング、近すぎる原子はその場で表示されます。

### 4. エネルギーで確かめる

<img src="docs/images/scan-ja.png" alt="積み重ねた BTA 2 分子の、ねじれと層間距離に対するエネルギーの図。最小の点に印がある" width="860">

**パラメータスキャン**では集合体の数値を変えながらエネルギーを調べられます。図は BTA 2 分子のねじれと層間距離を変えた例で、1189 点のうち最も安定なのはねじれ 57°・層間距離 3.7 Å でした（MMFF94・真空）。点をクリックするとその並び方が集合体に適用されます。

<img src="docs/images/dimer-ja.png" alt="BTA の２量体探索。最も安定な組は、3 本の水素結合で積み重なっている" width="860">

2 分子の向き合い方に見当がつかないときは**２量体の探索**が使えます。この例ではランダムな配置から始めて、3 本の水素結合で積み重なった組が自動で見つかりました。

### 5. 図や次の計算に使う

<img src="docs/images/looks.png" alt="同じ水素結合ナノチューブを、標準・ペーパー・スキーマ図の外観で表示したもの" width="860">

同じ[イソフタル酸のナノチューブ](docs/samples/isophthalic-nanotube.odasm)を 9 種類のうち 3 つの外観で表示したものです。画像は背景を透明にして保存できます。座標は PDB・MOL2・XYZ（結晶は CIF も可）で書き出してほかのプログラムに渡せます。

## 計算できること

| | |
|---|---|
| **力場** | MMFF94・MMFF94s・UFF・GAFF・GAFF2 を選べます。GAFF と GAFF2 の電荷には AM1-BCC を使います。UFF 以外では溶媒の誘電率に応じて電荷を弱められます |
| **半経験的計算** | 気相の AM1 計算ができます |
| **配座探索** | ETKDG・ランダム二面角・モンテカルロから方法を選べます。長い探索では GPU も使えます |
| **２量体探索** | 同種または異種の 2 分子をベイスンホッピングで探索し、結合エネルギーと相互作用エネルギーを求めます。分子は剛体としても柔軟にも扱えます |
| **パラメータスキャン** | 距離・角度・二面角・集合体の数値をいくつでも組み合わせて走査します。ほかの部分は固定も緩和もでき、結果は CSV に保存できます |
| **ソフトコア最適化** | 分子間の力を少しずつ強めながら複数の分子をまとめて緩和します |
| **物性など** | 分子式・精密質量・同位体パターン・元素分析・IUPAC 名・SMILES を表示し、沸点・密度・蒸気圧を推算します |

> **数値の位置づけ：** 並び方を比べて次に詳しく調べる候補を選ぶための手早い見積もりです。分子動力学や DFT、自由エネルギーの計算には対応していません。結晶は周期系ではなく有限の塊として計算します。結論は対象に合った方法で確かめてください。

## そのほかの特長

- **1 つのファイル：** 図・3D モデル・集合体・計算結果を `.odchem` にまとめて保存します。
- **ChemDraw と Office：** エディターが表示できない ChemDraw のオブジェクトも保存時に残ります。Windows では Word や PowerPoint の ChemDraw オブジェクトを [ChemDraw なしで編集](#-word--powerpoint-の-chemdraw-オブジェクトwindows)できます。
- **デザイン：** 論文向けの標準的なものから鉛筆やチョーク風まで、スライドやグラフィカルアブストラクト用の見た目を選べます。
- **11 言語：** 日本語 / English / 简体中文 / 繁體中文 / 한국어 / Deutsch / Français / Español / Italiano / Português (Brasil) / Русский で使えます。
- **無料のオープンソース：** Windows・macOS・Linux で同じように使えます。

## 🚀 はじめる

**ダウンロード**：[ホームページ](https://indigocarmine.github.io/open_draw_chemistry-site/)または[最新リリース](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)からインストーラかポータブル版を入手してください。ほかにインストールするものはありません。

> macOS：公証を受けていないため、初回は右クリック →「開く」で起動してください。<br>
> Windows：インストーラに署名がないため、SmartScreen の警告が出ることがあります。

**最初の集合体を作る**

1. 分子を描くか 3D のファイルを開きます。
2. 分子を描いた場合は「3D」▸「2D から 3D を生成」を選びます。
3. 「3D」▸「分子集合体を作成」を選び、「積層・らせん」や「環状」の手順を追加します。
4. 数値を変えて形を整えます。「パラメータスキャン…」でエネルギーの低い値を探すこともできます。

**ソースからビルドする**

Rust 1.95 以上が必要です。

```bash
cargo run -- path/to/file.cdx     # ファイルの指定は省略できます
```

OS ごとの注意やパッケージの作り方は **[開発ガイド](docs/DEVELOPMENT_ja.md)** を参照してください。

## 📝 Word / PowerPoint の ChemDraw オブジェクト（Windows）

**ChemDraw が入っていない PC** でも、Word や PowerPoint の文書の ChemDraw 構造式をダブルクリックすると、
このアプリのタブで開きます。保存（Ctrl+S）するかタブを閉じると、構造式と表示用の図が文書に書き戻されます。
オブジェクトは ChemDraw のオブジェクトのままなので、ChemDraw がある PC ではそのまま ChemDraw で開けます。

3D ビューも Office に貼り付けられます。「編集」▸「コピー」（または 3D ビューで `Ctrl+C`）のあと、
Word・PowerPoint・Excel に貼り付けると、表示どおり（表示スタイル・視点）のモデルが背景透過で埋め込まれます。
ダブルクリックするとこのアプリの 3D ビューで再び開き、保存するかタブを閉じると文書に反映されます。
オブジェクトの中身はモデルの MOL2 です。

設定はインストーラが現在のユーザーに対して行います。管理者権限は必要ありません。ChemDraw がある PC では、ChemDraw の設定は一切変更しません。手動で設定するときは次のコマンドを使います。

```sh
open_draw_chemistry.exe --register-ole     # 登録します
open_draw_chemistry.exe --unregister-ole   # 登録したものだけを削除します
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

- [chembuider-rs](https://github.com/IndigoCarmine/chembuider-rs)：構造式エディターのウィジェットと解析パネルを提供し、SMILES と IUPAC 命名を扱います。
- [cdx_file_rs](https://github.com/IndigoCarmine/cdx_file_rs)：ChemDraw ファイルを読み書きします。
- [molecule_optimizer_rs](https://github.com/IndigoCarmine/molecule_optimizer_rs)：分子力学と半経験的量子化学計算を純 Rust で行います。RDKit から移植した UFF・MMFF94・ETKDG と、AM1-BCC 電荷を使う GAFF、AM1 を備えています。3D 生成や最適化、スキャン、3D ファイルの読み込みも担います。
- [moleucle_3dview_rs](https://github.com/IndigoCarmine/moleucle_3dview_rs)：3D ビューを wgpu で描画します。
- [acauda-embed](https://github.com/IndigoCarmine/acauda-embed)：COM を使わずに AcaudaOffice の埋め込みオブジェクトを扱います。
- [egui](https://github.com/emilk/egui)：UI に使っています。
- [winit](https://github.com/IndigoCarmine/winit) と [egui-winit](https://github.com/IndigoCarmine/egui-winit) のフォーク：Wayland でのネイティブなドラッグ＆ドロップに対応します。
- [feos](https://github.com/feos-org/feos)：物性の推算に使います。PC-SAFT 状態方程式と Sauer, Stavrou & Gross（*Ind. Eng. Chem. Res.* 2014, 53, 14854、[doi:10.1021/ie502203w](https://doi.org/10.1021/ie502203w)）の官能基パラメーターを用います。

## 📄 ライセンス

AGPL-3.0-or-later です。[LICENSE](LICENSE) を参照してください。

## ™️ 商標について

- ChemDraw は米国における Revvity Signals Software, Inc. の登録商標です。
- Microsoft・Excel・PowerPoint・Windows・Word は Microsoft グループの企業の商標です。
- macOS は米国およびその他の国や地域で登録された Apple Inc. の商標です。
- Linux は米国およびその他の国における Linus Torvalds の登録商標です。
- そのほかの製品名や会社名は各権利者の商標または登録商標である場合があります。

Open DrawChemistry は独立したオープンソースプロジェクトです。上記の権利者とは提携しておらず、承認や後援も受けていません。製品名はファイル形式の互換性や連携先、対応する OS を説明するために使っています。
