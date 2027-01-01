# 開発ガイド

[English](DEVELOPMENT.md) · [README に戻る](../README_ja.md)

> **Rust 1.95 以上**が必要です（Wayland のドラッグ＆ドロップ用 `egui-winit` フォークによる）。

## Office（OLE）登録の詳細

登録は `HKCU\Software\Classes` の下だけに書き込みます。このアプリ自身の OLE クラス
（`OpenDrawChemistry.Document.1`。「挿入 ▸ オブジェクト」にも出ます）と、**ChemDraw が
インストールされていない場合に限り**、ChemDraw のクラスをこのアプリで開く `TreatAs` です。
ChemDraw がある PC では ChemDraw の設定は一切変更しません。後から ChemDraw をインストールした
場合は、もう一度 `--register-ole` を実行する（またはアンインストールする）と ChemDraw に戻ります。

3D モデルのクラス（`OpenDrawChemistry.Model3D.1`、`{35DB705A-FE80-473D-AE65-0D392D4E2B72}`）も同じコマンドで
登録されます。3D ビューのコピーはこのクラスのオブジェクトです。ストレージには `CONTENTS` にモデルの Tripos MOL2、
`ODC3DView` に表示（スタイル・輪郭線・外観・視点・大きさ）の JSON（輪郭線のチェックボックスは、以前のバージョン向けに
`outline_mode`（`On` / `Off`）と従来の `outline`（真偽値）の両方で書きます。読むときは `outline_mode` を優先し、その
`LookDefault` は外観本来の線として、なければ `outline` を読みます）、`ODC3DPicture` に図の PNG が入ります。Office での表示は、
図をアルファブレンドのビットマップとして持つ EMF で、背景の透過が保たれます（`src/ole_server/model3d.rs`、
`src/ole_server/picture.rs`）。

編集はこのアプリのウィンドウで行います（Word の中でのインプレース編集には対応していません）。
問題の調査には、`LocalServer32` のコマンドに `--ole-log <ファイル>` を加えると、
コンテナからの呼び出しがログに記録されます。

## ソースからビルドする

外部の化学ツールキットは不要です。3D 生成・分子力学・3D ファイルの読み込みは
[molecule_optimizer_rs](https://github.com/IndigoCarmine/molecule_optimizer_rs)、SMILES は
[chembuider-rs](https://github.com/IndigoCarmine/chembuider-rs) が担うので、ビルドに必要なのは
Rust ツールチェーン（と各プラットフォームのリンカ：Windows では MSVC Build Tools、macOS では Xcode
コマンドラインツール、Linux では[Linux でのビルドに必要なパッケージ](#linux-でのビルドに必要なパッケージ)のヘッダ）だけです。

```bash
cargo run -- path/to/file.cdx     # ファイルの指定は省略可
```

Windows 版は Visual C++ ランタイム（`msvcp140.dll`・`vcruntime140.dll`・`vcruntime140_1.dll`）を
アプリと同じフォルダに同梱しているので、`vc_redist.x64.exe` を入れていないまっさらな Windows でも動きます。

### MACE を使う

機械学習ポテンシャル MACE は、cargo feature `mace` を付けたビルドでだけ力場の一覧に出ます。
libtorch（数百 MB）が必要なため、配布版には入れていません。

```bash
cargo run --release --features mace-download   # libtorch 2.15.0（CPU 版）を target/ にダウンロードする
cargo run --release --features mace            # LIBTORCH が指す libtorch を使う
```

- Windows では、先に `RUSTFLAGS` を `-C target-feature=-crt-static` に設定します。アプリは C
  ランタイムを静的にリンクしますが（`.cargo/config.toml`）、libtorch の DLL は共有版を使うためです。
- cargo を通さずに起動するときは、libtorch の `lib` フォルダを `PATH`（Linux では
  `LD_LIBRARY_PATH`）に入れるか、ライブラリを実行ファイルと同じフォルダに置きます。
- モデルは付属しません。molecule_optimizer_rs の `tools/mace/export_torchscript.py` で一度だけ
  変換し（同リポジトリの `docs/mace-notes.md` を参照）、力場で MACE を選んで隣のボタンから `.pt`
  ファイルを指定します。環境変数 `OPEN_DRAW_MACE_MODEL` でも指定できます。MACE-OFF の重みは
  Academic Software License で、商用利用と再配布はできません。

## ラベルの略号（フラグメント）

`Ph` や `THF` のようなラベルは、同じ名前のフラグメントがあれば `x` で構造に展開されます。
フラグメントの出どころは 3 つで、同じ名前なら後のものが優先されます: chembuider-rs の組み込み、
このアプリのデータベース [`assets/fragments/`](../assets/fragments)、利用者のファイル
（「断片の管理」）。

アプリに略号を追加するには `assets/fragments/<名前>.json` を置くだけです。`build.rs` がこの
フォルダのファイルをすべてバイナリに埋め込みます。形式は chembuider-rs の `FragmentDef`
（「断片の管理」が保存するものと同じ）で、`atoms`（元素、結合長 1.5 の座標、電荷）、
`bonds`（`atoms` の番号と `Single`/`Double`/`Triple`）、`attach_idx`（ラベルの結合がつながる原子）
からなります。`next_attach_idx` は省略できます。この断片をキーで描いたあと、次のキーが続けて働く
原子（アルキル鎖なら端の炭素）で、なければ対象は変わりません。「断片の管理」では、ユーザー断片の
小さな図の原子をクリックして選びます。水素は書きません。`cargo test` が、各ファイルが読めること、名前がファイル名と
一致すること、展開できることを確認します。

ラベルには、構造を描かない組成式も書けます。塩（`K2CO3`）や、配位子の略号で書いた錯体
（`PdCl2(amphos)2`、`[(TMEDA)Zn(OH)(OTf)]3`、`Pd(dppf)Cl2·CH2Cl2`）です。展開してもラベルのまま
ですが、組成式と分子量が求まり、ステータスバー・解析ウィンドウ・反応表（当量・物質量・質量）で
使われます。組成式の中で使える基は、上のフラグメント（展開したときの置換基として、中のラベルも含めて
数えます。`TDP` なら 3 本の `OC12H25` も）と、
[`assets/formula_groups.toml`](../assets/formula_groups.toml) の組成式だけの項目（名前、別表記、
組成式）です。中に不明なもの（`R`）があるフラグメントには分子量が付きません。
展開で読めるラベルは、ラベルの結合をつけたまま展開した構造から数え、結合を受け入れる余地がないもの（2 つの炭素の
間の `Ph`）は `[Ph]` となり分子量は付きません。このファイルの配位子は、単結合 1 本か、金属への結合なら何本でも数えます。3D モデル・SMILES・物性推算・
名称も同じ読み方で（chembuider-rs の `expanded_drawing`）、展開できないラベルは読めないものとして扱います。結合が右から来るラベルは
逆向きに書きますが、名前は分けません（`OTBS` は `TBSO`、`TDP` は `TDP` のまま）。配位子を追加するには、このファイルに `[[group]]` を足し、`tests/formula_labels.rs`
に期待する分子量を足します。

名前は大文字・小文字を含めて書かれたとおりに照合します。`tmeda` や `COD` が読めるのは、`TMEDA` と
`cod` が `aliases` に挙げているからで、挙げていない綴り（`Cod`）は基になりません。元素記号と基の
名前は長いものから読み（`Co` はコバルト、`CO` は炭素と酸素）、文字がすべて元素記号として読める綴り
（`COD`、`DBU`）は、ラベル全体か、それだけを囲んだ括弧の中にあるときだけ基として読みます。
`()`・`[]`・`{}` は何重にも入れ子にでき、全角の括弧と数字は半角と同じに読みます。未知の基を含む
組成式や括弧が対応していない組成式には分子量が付かず、ステータスバーにその旨が表示されます。

### 矢印に書いた試薬

反応表は、矢印の上下のテキストも読みます。処理は chembuider-rs にあり、`src/reaction/conditions.rs` が
テキストを物質・量・条件に分け、`src/reaction/reagents.rs` がよく使う試薬と溶媒の名前の一覧です（`DMF` は
ラベルの基ではなく溶媒として読みます）。一覧にない名前は `src/reaction/written_formula.rs` が式として読みます。
ラベルの読み方より厳しく、基と配位子の表を別に持ち（上の `[[group]]` も使い、フラグメントは使いません）、2 通りに
読める名前には式を付けません。名前を加えるときは、この一覧と、隣の `reagents_masses.txt` にモル質量を書きます
（テストが式と照合します）。配位子は `written_formula.rs` の表に加えます。`reagents_sweep.txt` は、構造から計算した
698 物質のモル質量で、間違った式を出さないことをテストします（式が出ないのはよく、推測はいけません）。量は
`src/reaction/written_amounts.rs` が決め、分からないものや別の物質のものかもしれない量は空にします。
`conditions_amounts.txt` に 565 個の書き方とその読みがあり、物質と量をあらゆる順に並べるテストもあります。CDX・CDXML では、
テキストの列に `objecttag`（`ChemBuilder/WrittenReagent`）が付きます。以前の
バージョンで保存した表には `written` がなく、テキストを読みません。表を挿入し直すと読みます。

### 反応表の矢印

ChemDraw の表（グリッド）には、どの矢印のものかは書かれておらず、読むときは最も近い矢印のものとします。それが別の
矢印になるときは、ファイルの標準の部分で、矢印とグリッドに同じ鍵の `objecttag`（`ChemBuilder/TableArrow`）を付けます
（chembuider-rs の `src/molecule/cdx_table_arrow.rs`。読む順序もそこにあります）。`ODC/Molecule` タグが失われたり
古くなったりしても、表の行は変わりません。矢印がなくなっていれば `ReactionTable::ARROW_GONE` となり、表は入力欄の
ある列をそのまま持ち、ほかの矢印には付きません。どの表も自分の矢印が最も近いファイルには、このタグはありません。

### 構造のラベル

構造に名前（「1」「2a」）を付け、原子をそのラベルにできます。chembuider-rs の `Molecule::compounds` と
`Atom::compound` です（`src/molecule/compound.rs`、エディタ側は `src/widget/compound.rs`）。構造から求めた
値は保存しません。**図の化学を読むコードは、必ず `Molecule::resolve_compounds` を通してください**。
ラベルをその構造に置き換えた図が返ります。`MolecularFormula::of`、命名、`to_smiles`、`analysis_target`、
`three_d::part::scoped`、`mechanism::propose` は通しています。指す構造のないラベルは `Atom::compound` が
残るので、文字を読まずに不明として扱います（`C1` は炭素ではありません）。クリーンアップはラベルのまま
行います。テキストの中のラベルは太字と同じ文字の書式（`SpanStyle::label`、マークアップでは `{#:1}`）で、入力した文字から推測することはありません。`PageText::lines` には含まれないので、描画や書き出しには現れません。`PageText::labels` で取り出し、どの構造のものかは `Molecule::compound_in` が答えます。矢印の文字は、ラベルを 1 文字に置き換えて読みます（`src/reaction/written_labels.rs`）。メニュー項目は `src/ui/compound_items.rs`、ステータスバーの文は `src/compound.rs` にあります。

CDX と CDXML（chembuider-rs の `cdx_compound.rs`）では、ラベルは構造全体を中に持つ `Fragment` 型の節で、
`ChemBuilder/Compound` の印が付きます。元の構造も同じ key を持ち、`chemicalproperty` で名前の文字と
結び付きます。中だけの編集は outline では分からないため、元の構造が図にないラベルについては
`ODC/Molecule` の `inside` にハッシュを持たせています。

## アイコン

アイコンはすべて [`scripts/icons.py`](../scripts/icons.py) で、20 × 20 の格子に、線の色（ink）と
アクセント色の 2 つの役割で一度だけ描きます。変更・追加するときはこのファイルを編集して
`python scripts/icons.py`（Python 3 のみ、追加インストール不要）を実行します。
[`assets/icons/`](../assets/icons) の SVG と、アプリが描画に使う表 `src/widgets/icons/data.rs` が
書き出されます。追加するときは `Icon`（`src/widgets/icons.rs`）にも名前を足します。SVG と表が
食い違うと `cargo test` が失敗します。ホバー・選択・無効の絵は描きません。どのアイコンも、
両方のテーマで、`src/widgets/icons.rs` の `button_colors` が決める色になります。
`python scripts/icons.py --preview icons.html` で全部を一覧できます。

## ボタン

文字のある押しボタンには、egui のものではなく `src/widgets/button.rs` の `Button` を使います。`.icon(…)` で
文字の前にアイコンを付け、`.or(…)` で別の時に出る文字の幅も確保し、`.stops(…)` で、始めた処理を
同じ場所・同じ幅で止めるボタンに変わるようにします。アイコンだけのボタンは `icons::icon_button`、
メニュー項目と一覧の升目は egui のままです。

## 構造の型と、モジュールの依存

構造は、使い道に応じて次の 4 つの型で持ちます。1 つにまとめる予定はありません。

| 型 | 使い道 | 持つもの |
|---|---|---|
| `chembuider_rs::Molecule` | 図 | ラベル、見た目、ページ上の物。2D 座標（y は下向き） |
| `three_d::Model3d` と、集合体の `Component`・`Built`（`Atom3d`、`Bond3d`） | 3D モデルとそのファイル | 元素、座標（Å）、電荷、同位体、ラジカル、結合の次数と種類 |
| `molecule_optimizer_rs::Molecule` | 計算、3D ファイルの読み込み | 同じものと、そこから判定した化学的な性質 |
| `moleucle_3dview_rs::Molecule` | 3D 表示だけ | 座標（nm） |

- 3D 構造の正本は `Atom3d` と `Bond3d` だけです。原子や結合に情報を足すときは、ここと
  `src/three_d/convert.rs` に足します。同ファイルのテストが、すべての情報がファイルを往復することを確かめます。
- molfile を書くのは `src/three_d/ctab.rs` だけ、3D 形式の一覧は `three_d::StructureFormat` だけです。
- ファイルの書き込みは `fs_util::write_atomically`、3D ファイルの読み込みは `io::load_3d` を使います。

`src/` のモジュールは層になっていて、上の層は使いません。順序は `tests/layering.rs` にあり、破るとテストが
失敗します。おおまかには、`geometry` などの補助、`three_d`、`assembly`、各計算、`view_state` と `io`、
`canvas` と Office 連携、`document`、`ui`、`app` の順です。

## ファイル形式

文書は 3 層で保存され、それぞれが前の層を含みます：標準 CDXML ⊂ 拡張 CDXML ⊂ `.odchem`。

| 層 | 中身 | コード |
|---|---|---|
| 標準 CDX/CDXML（`.cdx`・`.cdxml`） | ChemDraw が読むとおりの図。エディタで表示できない ChemDraw のオブジェクトは、開いたファイルから引き継ぎます。 | `src/io.rs`（`encode`・`decode`） |
| 拡張 CDX/CDXML（拡張子は同じ） | 標準のファイルに、文書の `objecttag`（`ODC/Molecule`）を 1 つ加えたもの。エディタの構造を JSON で持ち、ファイルを標準の方法で読んだ結果の概要（原子・結合・矢印・テキスト・表・括弧、位置は 1/1000 単位。定義は 1.x を通じて固定）と、0.14〜0.16 向けにそのハッシュを添えるので、図がそのまま戻ります。標準の読み込みで得られる構造・矢印・テキスト・表・括弧が保存時と同じならタグの構造を使い、それらが ChemDraw で編集されていれば標準の読み込みになります。エディタが表示しないオブジェクトだけの変更なら、タグの構造のままです。ページの図形（記号・四角・軌道・その他の矢印など）は別にハッシュで確かめ、ChemDraw で変えられたとき（と、図形を編集できなかった版のファイルのとき）は、図形だけを標準の読み込みから取ります。 | `src/io.rs`、`src/io/cdx_ext.rs` |
| `.odchem`（ZIP。新しい文書の既定） | `manifest.json`（形式名・版・部品の一覧）、`drawing.cdxml`（拡張 CDXML。取り出せば ChemDraw で開けます）、`assembly.odasm`、`model3d/model.mol` と `model3d/meta.json`（3D モデルの molfile と、そのエネルギー・力場・元にした図の原子・拘束・固定原子）、`conformers/conformers.sdf` と `conformers/meta.json`（最後の配座探索。配座を他のプログラム向けの SD ファイルにしたものと、アプリが読み戻す設定・探索した構造・保った拘束・配座の完全な精度の座標）、`scan/scan.json`（最後のパラメータスキャン。軸、各点のエネルギー、緩和スキャンの最小化した構造、スキャンした集合体の設計または 3D モデル。開き直しても点を適用できます）、`view.json`（ズーム・パン・表示中のビュー・3D ビューのカメラ）。 | `src/io/package.rs`、集合体の部品は `src/assembly/file.rs`、3D モデルは `src/three_d/saved.rs`、配座探索は `src/conformer/saved.rs`、スキャンは `src/scan/saved.rs` |

CDX/CDXML のファイルには、3D モデル・集合体（［ファイル］→［書き出す］→［集合体…］で別の `.odasm` ファイルに保存します）・
計算結果は入りません。これらがある文書を CDX/CDXML に保存すると、入らなかったものをステータスバーに表示します。
3D モデルの生成中や最適化中に `.odchem` に保存すると、表示中のモデル（生成中はなし）を保存し、そのことをステータスバーに表示します。
配座探索とスキャンは終わったものを保存します（キャンセルしたものは、それまでの結果を保存します）。実行中に保存すると、
それを除いて保存し、そのことをステータスバーに表示します。配座探索やスキャンの部品が読めない `.odchem` は、
その結果を除いて開き（計算し直せるため）、そのことを表示します。図・集合体・3D モデルが壊れているときは、ファイル全体を開きません。

3D と集合体の形式は文書ではなく交換用の形式です。モデルや集合体から一方向に書き出し、読み込むと
新しい文書（2D の図は座標から作ります）か単量体になります。読むのは最初の 1 レコードだけです。

| 形式 | 読み込み | 書き出し |
|---|---|---|
| MOL・SDF・XYZ・PDB・MOL2 | `src/three_d/read.rs` | 3D モデルから：`src/three_d/mod.rs`（`export_with`） |
| PDB・XYZ・MOL2・CIF（結晶） | — | 集合体から：`src/assembly/export.rs`（`export`） |

2D の図は、`io::export` で SMILES と PNG にも書き出せます（PNG は `src/picture.rs`）。PNG はどの OS でも
同じです。フォントを指定していない文字は chembuider-rs が持つ Arimo（Arial と同じ字幅）で、それにない文字は
アプリの Noto Sans で描きます。Office 用の図（`src/ole/clipboard.rs`）は、chembuider-rs が Arial で描きます。

何をどの形式で書き出せるかは、`src/export.rs` の 1 つの表にあります。書き出すものごとに［ファイル］→［書き出す］の
1 行があり、形式は保存ダイアログで選びます。ダイアログは一覧で選ばれた形式を教えないので、ファイルの拡張子で決めます。
ファイルのダイアログは（MACE のモデルを選ぶもの以外）すべて、`src/app/files.rs` のコマンドから `src/app/dialogs.rs` を通して開きます。
テストでは、ダイアログの代わりにテストが答えを渡します。

## 利用者ごとのファイル・自動保存・クラッシュの記録

アプリ自身のファイルは利用者ごとのフォルダ（`crate::user_dir`）に置きます。Windows では
`%APPDATA%\OpenDrawChemistry`、macOS では `~/Library/Application Support/OpenDrawChemistry`、
それ以外では `~/.config/open-draw-chemistry` です。設定は eframe の保存先にあり、このフォルダではありません。

| フォルダ | 中身 | コード |
|---|---|---|
| `fragments/` | 利用者の断片（「断片の管理」）。 | `src/fragments.rs` |
| `recovery/` | 未保存の変更がある文書の自動保存のコピー。実行中のアプリごとに `session-<pid>-<時刻>/` があり、`<n>.odchem`（保存で書くのと同じパッケージ）と `<n>.json`（元のファイル・タイトル・書いた時刻）を置きます。復元できなかったコピーは `unreadable/` に残します。 | `src/recovery/`、`src/app/recovery.rs` |
| `crash-reports/` | アプリを終わらせたパニックごとの `crash-<時刻>-<pid>.log`（メッセージ・場所・版・スタック）。新しい 20 件を残します。 | `src/recovery/crash.rs`、`src/fatal.rs` |
| `compute-speeds.json` | CPU と GPU の速さの記録（計算の種類・規模・原子数ごと）と、両者の名前。同時に動いているアプリはどれも書き足します。消しても構いません。 | `src/compute/speeds.rs` |
| `gpu-compute-<pid>.txt` | そのアプリが GPU で計算している間だけあります。残っていると、利用者が選び直すまで GPU を使いません。 | `src/compute/gpu.rs` |

未保存の変更がある文書は 60 秒ごとにコピーします（エンコードと書き込みは専用のスレッドで行います）。
文書を保存したとき、閉じたとき、「保存しない」で終了したときにコピーを消します。実行中のアプリは
自分のセッションの `session.lock` をロックしています（プロセスがどう終わっても OS が解放します）。
そのため複数のアプリを同時に動かせます。起動時には、ロックを取れたセッション（終了したアプリのもの）だけを
引き継ぎ、そのコピーをダイアログで示します（復元・破棄・後で決める）。復元した文書は元のファイルの
未保存の変更として開き、保存するまでコピーを残します。CDX/CDXML の文書の 3D モデル・集合体・計算結果は
そのファイルに入らないため、パッケージとして保存するまで未保存として扱います（`Document::unheld_work`）。
ChemDraw ファイルに保存してもコピーはそれらを残し、復元で戻します。OLE サーバー（埋め込みオブジェクト）は自動保存しません。

ファイルを開く・ドロップする・貼り付けるときの読み込みは `io::guarded` を通すので、パーサーのパニックは
アプリの終了ではなく「読み込めませんでした」というエラーになります。それ以外でメインスレッドがパニックすると、
どの OS でもクラッシュの記録を書きます。次回の起動時に、前回予期せず終了したことと記録の場所を表示します。
ウィンドウがまだ表示されていなかったときだけは、リリースビルドではその場でも
メッセージボックスで知らせます（`src/fatal.rs`）。次の起動も同じところで止まるかもしれないためです。ウィンドウが
ある間は、パニックの途中でメッセージボックスを出すと、アプリのコードがまた動いたり、止まったままになったりする
ことがあるので、出しません。

## デスクトップから開くファイル

Windows と Linux は、ファイルをコマンドラインに付けてアプリを起動します。macOS は代わりに Apple イベントを、
動いているアプリにも送ります。`src/opened.rs` が winit のアプリケーションデリゲートとは別に受け取り、
ウィンドウが新しいタブで開きます。`.odchem` の種類は `installer/windows.iss`、`installer/linux/`、
`installer/macos/document-types.plist`（cargo-bundle が `Info.plist` に入れます）で宣言しています。

## Linux のクリップボード

2D の図をコピーすると、アプリ自身の形式の文字と PNG を同時に渡します（`src/ole/linux.rs`）。egui が使う arboard は
両方を同時に渡せないので、Wayland では wl-clipboard-rs で、X11 ではアプリ自身のウィンドウから渡します。
どちらもできないときは、文字だけをコピーします。渡すのは動いているアプリで、終了した後に残るかどうかは
デスクトップのクリップボードマネージャーによります。

## リリースする

リリースは `v*` のタグを push することで行います（`.github/workflows/release.yml`）。タグを付ける前に、リリースするコミットで次のことを済ませてください。

1. **`Cargo.toml` と `Cargo.lock` のバージョンを一緒に上げる。** `Cargo.toml` の `version` を変え、
   `cargo check` を実行して（`Cargo.lock` のこのパッケージの項目が書き換わります）、両方をコミットします。
   CI でもリリースでもビルドはすべて `--locked` なので、`Cargo.lock` が合っていないとそこで止まります。
   リリースのバージョンはタグで決まります（後述）。`Cargo.toml` のバージョンは、それ以外のビルドが
   後ろに `-dev` を付けて名乗るものです。
2. **[`CHANGELOG.md`](../CHANGELOG.md) にそのリリースの節を書く。** Release の本文は、マージされた
   プルリクエストから自動で作られます（`generate_release_notes`）。公開されたら Release を編集し、
   CHANGELOG の節を貼り付けてください。
3. **git の依存はすべて `rev` で固定する。** 固定先は、その依存のリポジトリのデフォルトブランチから
   たどれるコミットにします。`branch` や `tag` の指定、マージされていないブランチにしかないコミットは不可です。
   ブランチは force-push や削除を、タグは付け替えをされることがあり、リリースしたタグはあとからでも
   ソースからビルドできる必要があるためです（`molecule_optimizer_rs` は、そのタグ `v0.5.0` のコミットで固定しています）。
   `[patch.crates-io]` のフォークや、依存の依存の git 依存（chembuider-rs 経由の `cdx_file_rs`）も対象です。
   `Cargo.lock` に、すべての `git+` の取得元がコミットとともに載っています。
4. **シークレット `UPDATE_SIGNING_KEY` が設定されていることを確かめる。** `resources/update-signing.pub`
   には本物の鍵が入っているので、シークレットが無いか鍵と合わないと、`scripts/sign-update-assets.sh` が
   すべてのビルドが終わったあとでリリースを止めます（[更新の署名](#更新の署名)を参照）。
5. **ファイル形式を固めるリリースでは**（1.0.0、または保存するファイルに新しい内容が加わる 1.x）、
   互換性テスト用のファイルをこのコミットから、バージョンを上げたあと、タグを付ける直前に書き出します。
   `APP_VERSION` をリリースのビルドと同じにすると、パッケージに `-dev` ではなくリリースのバージョンが記録されます。

   ```bash
   APP_VERSION=1.0.0 cargo test --lib -- --ignored write_v1_compat_fixtures
   ```

   `tests/data/compat/v1.0/` のファイルはその後、1.0 が書いたものの記録となり、`tests/compat_v1.rs` が
   以後のすべてのバージョンでこれを開いて確かめます。**古いバージョンのファイルは二度と書き直さないでください。**
   書き出す側（`src/compat_fixtures.rs`）が変わっても同じです。後のバージョンがこれを開けないのは約束を
   破っているということなので、直すのはコードであってファイルではありません。保存するファイルに新しい内容
   （新しい形式のバージョンや部分）が加わる 1.x リリースでは、そのリリース専用のディレクトリ
   `tests/data/compat/v1.<minor>/` を作り、同じようにそのリリースで書き出して、それを開くテストを
   `v1.0/` と並べて加えます。

そのうえでタグを付けて push します。

```bash
git tag v1.1.0
git push origin v1.1.0
```

ワークフローはタグが `vX.Y.Z`（後ろに付記があってもよい）であることを確かめ（それ以外なら止まります）、
タグからバージョンを取り出します（`v1.1.0` → `1.1.0`）。これを `APP_VERSION` としてビルドに渡し、
`build.rs` がバイナリに埋め込みます（バージョン情報ウィンドウ、保存した `.odchem` に記録されるバージョン、
クラッシュの記録、更新の確認、Windows では実行ファイルのバージョン情報）。インストーラ・`.deb`・`.dmg` にも渡します。
つまりリリースのバージョンは `Cargo.toml` ではなくタグが基準です。

手動実行（**Actions → Release → Run workflow**）した場合は、パッケージを `0.0.0-dev` としてビルドし（中のアプリは `Cargo.toml` のバージョンに `-dev` を付けて名乗ります）、Release を作らずに成果物だけをアップロードします。ワークフロー自体の動作確認に便利です。

Release が公開されるのは、タグを付けたコミットで CI のチェック（`ci.yml`：フォーマット、clippy、ライセンス表記、3 OS でのテスト）が通ったときだけです。チェックはビルドと並行して走ります。`v1.1.0-rc.1` のように後ろに付記のあるタグはプレリリースとして公開され、「Latest」にはならず、アプリの更新確認にも出ません。

## 第三者ライセンス

`THIRD-PARTY-LICENSES.txt` には、アプリに組み込まれているすべてのクレートのライセンスと著作権表示が入っています。MIT・BSD・Apache-2.0 など大半のライセンスは、バイナリとともにこれを配布することを求めています。どのパッケージにも `LICENSE` と並べて同梱し（Windows はアプリのフォルダ、macOS は .app の `Contents/Resources`、Linux は `/usr/share/doc/open-draw-chemistry`）、バージョン情報ウィンドウでも表示します（バイナリに埋め込み）。

このファイルは [cargo-about](https://github.com/EmbarkStudios/cargo-about) が `Cargo.lock` から作り、`scripts/third-party-licenses.py`（Python 3 が必要）がどの OS でも同じ内容に整えます。依存関係を変えたら作り直してください。

```bash
cargo install cargo-about --locked --features cli --version 0.9.3
bash scripts/third-party-licenses.sh
```

アプリの画面の文字に使うフォント `assets/fonts` は、Google の Noto Sans から `scripts/ui-fonts.py`（Python 3 と fonttools が必要）で文字を絞り、行の高さをそろえて作ったものです。`locales/` にフォントにない文字を足すとテストが失敗するので、そのときにこのスクリプトを実行してください。ライセンス `assets/fonts/OFL.txt` も上のファイルに入ります。

ファイルが古いとき（`--check`）、または `about.toml` の `accepted` に無いライセンスの依存があるとき、CI は失敗します。新しいライセンスを `accepted` に足す前に、AGPL と両立するか確認してください。

## 更新の署名

アプリは起動時に GitHub の最新の Release を確認します（`src/update/`）。自動でインストールするのは、
アセットの署名がアプリに組み込まれた公開鍵 `resources/update-signing.pub` で検証できたときだけです。
このファイルに本物の鍵が入るまでは中身がプレースホルダーで、アプリは何もインストールせず Release ページを開きます。

| インストール形式 | 更新ダイアログで「はい」を選ぶと |
| --- | --- |
| Windows インストーラ | `…-setup.exe` をダウンロードしてアプリを終了し、インストール時と同じモード（`/CURRENTUSER`、または UAC の確認が出る `/ALLUSERS`）で `/SILENT` 実行してから再起動 |
| Linux AppImage | 新しい AppImage をダウンロードし、古いファイルに rename で置き換えて再起動。新しいものが起動しなければ古いファイルに戻す |
| macOS `.app` | `.dmg` をダウンロードし、`hdiutil` と `ditto` でアプリを取り出し、バンドルを入れ替えて（`renamex_np` の `RENAME_SWAP`、ファイルシステムが対応しなければ 2 回の rename）再起動。新しいものが起動しなければ古いバンドルに戻す |
| Windows ポータブル zip、Linux `.deb`、その他 | Release ページを開く |

ダウンロード・検証・インストールに失敗した場合も Release ページを開きます。Windows のセットアップは、
ユーザーが書き込めるディレクトリで待つので、実行の直前にもう一度検証します。

AppImage と `.app` の更新は、新しいバージョンをアプリの横に置き、以前のバージョンもそこに残します。名前は
`.open-draw-chemistry-update-*`（以前のバージョンは `.open-draw-chemistry-update-old-*`）です。
次回以降の起動時に、1 日より古いものを削除します。以前のバージョンを削除するのは、それが属するアプリが元の場所に
戻っているときの、そのアプリだけです。インストールを完了も取り消しもできないときは両方のバージョンをディスクに残し、
その場所をメッセージボックスで知らせます。

パラメータスキャンや 3D の処理の実行中にダウンロードが終わっても、アプリは終了しません（終了すると処理が止まるため）。
代わりに「今すぐ再起動」のウィンドウを出して待ちます。

署名の準備は最初に一度だけ行います（OpenSSL 3 が必要）:

```bash
bash scripts/gen-update-key.sh ~/open-draw-chemistry-update-signing.pem
gh secret set UPDATE_SIGNING_KEY --repo IndigoCarmine/open_draw_chemistry \
  < ~/open-draw-chemistry-update-signing.pem
git add resources/update-signing.pub   # コミットする
```

秘密鍵はリポジトリに入れず、バックアップを取ってください。アプリはビルド時に組み込まれた鍵しか信用しないので、
**鍵を替えると、インストール済みのアプリは新しい鍵のビルドへ更新するその一度だけ Release ページに進みます**。
鍵の生成スクリプトは、既存の秘密鍵ファイルも、実際の鍵が入った `resources/update-signing.pub` も上書きしません。

タグをリリースすると、`scripts/sign-update-assets.sh` が各アセットの横に `<asset>.sig` を書き出します。
`resources/update-signing.pub` が placeholder のままでシークレット `UPDATE_SIGNING_KEY` がなければ、警告を出して署名しません。実際の鍵がコミットされているのにシークレットがないとき、およびシークレットが鍵と一致しないときはリリースを止めます。
署名は次のテキストに対する 64 バイトの ed25519 署名です。ファイルの内容だけでなく、名前（つまりバージョン）にも結び付いています。OpenSSL でも検証できます:

```text
open-draw-chemistry-update-v1
<アセット名>
<アセットの sha256（小文字の 16 進）>
```

鍵をコミットする前のビルドと、`.sig` のない Release への更新は自動ではできず、Release ページを開きます。

`cargo test real_ -- --ignored` は実際の API とダウンロードの経路をネットワーク越しに確認します。

### オンライン検索

`src/online.rs` は、構造の IUPAC 名を NCI/CADD Chemical Identifier Resolver
（`cactus.nci.nih.gov`）に問い合わせます。表示は `src/ui/online_row.rs` です。通信は更新の確認と同じ `Transport`
で、行き先はこのホストだけです。テストでは偽の通信を使います。実物は `cargo test real_nci -- --ignored` で確かめます。

- **同意**：NCI は送られた構造を[記録します](https://cactus.nci.nih.gov/ncicadd/privacy.html)。利用者が同意するまで何も送りません。
  同意後も、1.5 秒変わらなかった構造だけを、起動ごとに 1 回ずつ送ります。
- **利用条件**（2026 年 12 月に確認）：URL API の利用規約、ライセンス、回数制限の記載はありません。
  [免責事項](https://cactus.nci.nih.gov/ncicadd/disclaimer.html)は、正確さも、第三者の権利を侵害しないことも保証していません。

### HTTPS

アプリのライセンスは **AGPL-3.0-or-later** で、Apache-2.0・MIT・BSD などのコードを組み込めます。
HTTPS は OS のものを使うので、TLS ライブラリはリンクも同梱もしません:

| プラットフォーム | HTTPS |
| --- | --- |
| Windows、macOS | `ureq` + `native-tls`（SChannel、Security.framework） |
| Linux | システムの `curl` を別プロセスとして実行（`src/update/curl.rs`） |

Linux に `curl` がないと、更新の確認はオフラインのときと同じく黙って失敗し、更新は案内されません。
`.deb` は `curl` パッケージを recommends にしています。

`openssl` は `Cargo.lock` と、`cfg` を無視する
`cargo tree --target all` の出力には残ります。`native-tls` が Linux 向けに宣言しているためですが、
このアプリは Linux で `native-tls` を使わないので、ビルドされることはありません。

## 署名と公証（notarization）について

macOS の `.app` は **アドホック署名**（`codesign --sign -`）です。これは Apple Silicon で「アプリが破損しています」と言われずに起動させるために必要な最低限の署名で、公証は通っていません。そのため利用者は初回のみ右クリック →「開く」で起動する必要があります。正式に配布するには有償の Apple Developer アカウント、Developer ID による `codesign`、`xcrun notarytool submit` が必要です。

Windows のインストーラも未署名なので、ダウンロード時に SmartScreen の警告が出ます。署名にはコードサイニング証明書と `signtool` が必要です。

## ローカルでインストーラをビルドする

```bash
cargo build --release

# Windows（Inno Setup 6 が必要）：アプリのフォルダ（ポータブル zip の中身）を作ってからインストーラ
bash scripts/stage-windows.sh           # -> target\stage\windows\
iscc installer\windows.iss              # -> dist\

# Linux .deb（cargo-deb が必要）
bash scripts/stage-linux.sh target/deb-root
cargo install cargo-deb && cargo deb --no-build

# macOS ユニバーサル .app（cargo-bundle と両アーキテクチャの Rust ターゲットが必要）
# .github/workflows/release.yml の macos ジョブ（scripts/bundle-macos.sh）を参照してください。
# さらに .dmg を作る場合は `brew install create-dmg` が必要です
```

## 操作感

各ビューは、マウス・トラックパッド・キーを直接は読みません。chembuider-rs の入力インターフェース（`chembuider_rs::input::InputMap`：移動、拡大・縮小、回転、選択、コマンド）に、ユーザーが何を求めているかを尋ねます。egui の入力からそれに答えるのが、推奨の `Recommended` です。アプリの全ビューが使うものは [`src/input.rs`](../src/input.rs) で決めます。アプリ自身のショートカットは [`src/ui/app_keys.rs`](../src/ui/app_keys.rs) にあります。

| 変えたいもの | 変える場所 |
| --- | --- |
| スワイプとピンチ | chembuider-rs の `src/input/trackpad.rs` |
| トラックパッドとホイールの判別（どちらかを伝えてくるのは macOS だけ） | chembuider-rs の `src/input/device.rs` |
| ホイールとボタン | chembuider-rs の `src/input/mouse.rs` |
| このアプリだけの挙動 | `src/input.rs` に専用の `InputMap` を作る |

テストは、決まった操作列を再生し、1 フレームごとにリポジトリ内の記録と比べます。

```bash
cargo test --lib as_recorded               # このリポジトリ: 3D、集合体、アプリのキー
cargo test --lib -- input:: feel_tests     # chembuider-rs: レイヤ単体と 2D エディタ
```

記録は、このリポジトリでは `tests/data/feel/`、chembuider-rs では `src/widget/feel/` にあり、マウスとトラックパッドは別のファイルです。**トラックパッドのための変更で変えてよいのは、トラックパッドの記録だけです。** 記録を取り直すには、ファイルを消してテストを 2 回走らせ（1 回目は書き出して失敗します）、差分を確認します。

## 操作の台本

`src/app/eguitest_trial.rs` のテストは、[eguitest](https://github.com/IndigoCarmine/eguitest) で操作の台本（クリック、ドラッグ、キー）をウィンドウ全体に対して再生します。画面は出ません。1 フレームごとの状態を `tests/data/eguitest` の記録と比べます。

- **UI の動きを意図して変えたとき**は、記録を作り直し、差分を読んでからコミットします: `EGUITEST_UPDATE=1 cargo test --lib eguitest_trial`。記録はどの OS でも共通です。
- **台本の動きを見るとき**は、画像付きのページにします: `EGUITEST_REPLAY="undo: menu" cargo test --lib --features eguitest/replay eguitest_trial::undo_three_ways`。ページは `target/eguitest-replay` にできます。テストは失敗と表示されますが、仕様です。
- **いろいろな大きさや言語のウィンドウの画像**: `cargo test --lib --features ui-pictures ux_windows`（または `ux_langs`）。`target/ux-review` にできます。
- **README の画像**（`docs/samples` から作ります）: `cargo test --lib --features ui-pictures readme_pictures`。`target/readme` にできます。グラフィックカードが必要です。`docs/images` の画像は 256 色に減らしたもので、`looks.png` はそのうち 3 枚を横に並べたものです。
- `eguitest_trial/coverage.rs` は、すべてのコマンドと `docs/KEYS.md` の行について、どの台本が確かめているかの一覧です。コマンドや行を足したら、ここにも足してください（`Todo` でも構いません）。

台本は人と同じように、パレット、メニュー、マウス、キーで操作し、部品は名前で指します。ファイルダイアログ、ブラウザ、実物のクリップボードは使いません。

## act でワークフローを試す

[`act`](https://github.com/nektos/act) を使うと Docker 上でワークフローをローカル実行できます。

```bash
act -W .github/workflows/ci.yml -j lint
act -W .github/workflows/release.yml -j linux
```

`act` で動かせるのは Linux ジョブだけです。`windows` と `macos` ジョブは実際のランナーが必要です。使用するランナーイメージは [`.actrc`](../.actrc) に固定しています。

## Linux でのビルドに必要なパッケージ

```bash
sudo apt-get install -y \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libwayland-dev libegl1-mesa-dev \
  libgtk-3-dev libssl-dev
```

