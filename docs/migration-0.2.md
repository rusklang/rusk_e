# 0.1.1 から 0.2 への移行

## 値を更新する関数

0.2 は変数への代入、通常の引数、戻り値で値をコピーします。配列・構造体・辞書の要素もこの規則に従います。呼び出し元に変更を残す仮引数には `ref` を付けます。呼び出し側では変数名をそのまま書きます。

```rusk
fn bump(ref x: Int) { x += 1; }
let n = 3;
bump(n);
wt n;  // 4
```

0.1 の `let a := b;` で作っていた共有先は、0.2 で `let a = b;` とすると独立します。辞書から取り出した配列を編集して格納し直す場合は、`let row = table[key]; row.push_back(value); table[key] = row;` と書けます。カーソルやスライスから書き換えを所有元に伝えていたコードは、所有元を `ref` で受け取る操作へ移せます。

## コンパイルと提出

| 用途 | コマンド |
| --- | --- |
| LLVM 経由で実行ファイルを作る | `rusk compile main.rusk -o main` |
| LLVM IR を確認する | `rusk transpile main.rusk --target llvm-ir -o main.ll` |
| 提出用の単一 C++20 ソースを作る | `rusk transpile main.rusk --target cpp -o main.cpp` |
| 0.1.1 の構文・共有規則で C++ を生成する | `rusk --compat=0.1 compile main.rusk -o main.cpp` |

配布アーカイブの `rusk` と `rusk-0.1` を同じディレクトリに置くと、`--compat=0.1` は同梱の 0.1.1 を使用します。通常の `compile` の最適化レベルは `-O2` です。

## C++ extern を含むプログラム

0.1.1 の `extern fn`・`extern type`・`extern symbol` と、テンプレート中の `@{...}` は、`rusk --compat=0.1 compile` で従来どおり使えます。0.1.1 の `Obj<T>` の同一性、解放時に実行する C++ コールバック、`Unit` のオブジェクト返却、標準宣言による C++ コードの展開を必要とする場合もこの経路を使います。通常の 0.2 ソースへ移す場合は、外部コードの入出力や効果を Rusk の関数で表現します。

たとえば `tests/cases/named_enumerate` は、旧版で C++ テンプレートから参照していた `enumerate` を、同じ戻り型の Rusk 関数から呼びます。一方、C++ のデストラクターが動く回数を直接確かめる旧テストは、配布候補の互換経路で原文をコンパイルし、ASan・LSan・UBSan を有効にした実行結果を照合します。

[名前付き引数を使うイテレーターの移植例](../tests/cases/named_enumerate/) · [旧版のメモリ検査](../tests/legacy_sanitizers.py) · [互換性台帳](../compatibility/0.1.1/)

循環グラフは `Vec<Node>` に頂点を置き、辺に頂点番号を格納すると、閉路を保ったままグラフ全体をコピーできます。移植例は二つの辺をたどってコピー側の始点を更新し、元の頂点の値を確かめています。[循環グラフのコピー](../tests/cases/cyclic_graph_copy/main.rusk)

## ジャッジ用解答の移植

0.1.1 の検証用解答199本のうち、41本はバイト単位で同じソースを使います。154本は `:=` を `=` に置き換えています。Library Checker の18解答はすべてこの二つに含まれます。`python3 -B tests/compatibility.py check ../rusk/target/rusk_c` は固定版の各ファイルと比較し、互換性台帳の `source_form` を検証します。

| 個別に修正した解答 | 0.2 への変更 |
| --- | --- |
| AtCoder ABC247 D | `Deque.front()` から取り出した個数を減らしたあと、`set` で先頭に書き戻す。 |
| AtCoder ABC285 D | 利用者名と頂点番号の対応を追加する関数の辞書引数に `ref` を付ける。 |
| AtCoder 典型90 029 | 区間境界を追加する関数の順序付き辞書引数に `ref` を付ける。 |
| AOJ ITP1_3_C の Option 版 | 値を返すブロック内で、最初の整数を読めた場合の束縛と EOF 時の脱出を `let Some(first) = … else { break cases; };` と書く。 |

AOJ の53解答は公開サンプル86件、AtCoder の128解答は固定版の全377サンプル、Library Checker の17問18解答は公式 checker の346ケースで検証します。AtCoder の提出用 C++20 ソースには 512 KiB の上限も適用します。

## 検証結果の読み方

`python3 -B tests/compatibility.py report` は固定した 0.1.1 の API、演算子、文書の節、検証ソース、回帰テストを集計します。`migration` はソースの変更または明示的な実行経路を必要とします。`route` が `compat=0.1` の項目は、同梱の旧版での検証結果です。`partial` と `pending` には、未移植の動作と、個別の根拠をまだ登録していない項目が残っています。

`tests/legacy_package.py` の結合テストは配布候補の CLI を起動します。旧コンパイラー自身の Rust 単体テストと Python ツールのテストは、固定リビジョンのソースに対して実行します。LLVM 経路と提出用 C++20 の照合は `tests/verify.py compare` と `tests/verify.py sanitizers` で別途行います。
