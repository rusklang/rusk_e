# Rusk ε版

値のコピーを基本とするRuskを開発しています。`wt 42;` や `wt 'A';` のように、10進整数や文字を出力できます。複数の文を書けます。`let` で変数を宣言すると初期値から `Int` または `Char` が決まり、あとから同じ型の値を代入できます。

```rusk
let x = 1;
wt x;
x = 42;
wt x;
```

この例は `1`、`42` を1行ずつ出力します。同じ名前での再宣言や宣言前の変数参照はエラーになります。

```sh
cargo run --locked -- compile examples/hello.rusk -o /tmp/rusk-epsilon
/tmp/rusk-epsilon
```

`compile` は Clang を呼び出して実行ファイルを作ります。`-o` を省略した場合は作業ディレクトリに `a.out`（Windows では `a.exe`）を作ります。使用する Clang は環境変数 `CLANG` で指定できます。

`transpile` の出力形式は `--target` で指定します。`llvm-ir` が既定値です。`cpp` は指定できますが、現在は未実装のエラーを返します。`-o` を省略すると標準出力に書き出します。`transpile` の実行に Clang は不要です。

```sh
cargo run --locked -- transpile examples/hello.rusk --target llvm-ir -o /tmp/rusk-epsilon.ll
```

最初の例の実行ファイルは `42` と改行を出力します。`examples/character.rusk` を使うと `A` と改行を出力します。

文字リテラルは単引用符で囲みます。ASCII文字1個、またはエスケープ `\n`、`\r`、`\t`、`\0`、`\\`、`\'`、`\"` を指定できます。改行文字は `\n` で書きます。

コンパイルは Parol で生成したパーサーで始まり、CST、AST、HIR、LIR を経てテキスト形式の LLVM IR を生成します。HIR では変数の名前解決と型検査を行います。LIR は型付きローカル変数と一つの基本ブロックを持ちます。ブロック内では `Assign` で同じローカル変数に繰り返し代入できます。`Write` は `Char` の定数またはローカル変数の値を1文字出力します。現時点の整数値は文の順に追跡して、HIR から LIR への変換で出力を10進の各桁に展開します。`wt` の末尾の改行も `Write` で表します。LLVM IR ではローカル変数を `alloca`・`load`・`store`、各 `Write` を1回の `putchar` 呼び出しで表します。

処理系は [MIT](LICENSE) で配布します。生成した LLVM IRに含まれるRusk提供コードには [MIT-0](LICENSE-MIT-0) も適用できます。

## テスト

`bash tests/run.sh` で出力テストを実行します。ケースを追加するときは、`tests/cases/` に同じ名前の `.rusk` と `.out` を置きます。`.rusk` にはコンパイルする Rusk ソース、`.out` には改行を含む期待どおりの標準出力を書きます。テストは `compile` が作る実行ファイルと、`transpile` が出力した LLVM IR を Clang でビルドした実行ファイルをそれぞれ実行し、標準出力を `.out` と照合します。
