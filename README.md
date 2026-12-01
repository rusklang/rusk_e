# Rusk ε版

値のコピーを基本とするRuskを開発しています。`wt 42;` や `wt 'A';` のように、10進整数または文字のリテラルを一つ出力できます。

```sh
cargo run --locked -- compile examples/hello.rusk -o /tmp/rusk-epsilon.cpp
g++ -std=c++20 /tmp/rusk-epsilon.cpp -o /tmp/rusk-epsilon
/tmp/rusk-epsilon
```

実行すると `42` と改行を出力します。`examples/character.rusk` を使うと `A` と改行を出力します。

文字リテラルは単引用符で囲みます。ASCII文字1個、またはエスケープ `\n`、`\r`、`\t`、`\0`、`\\`、`\'`、`\"` を指定できます。改行文字は `\n` で書きます。

コンパイルは Parol で生成したパーサーで始まり、CST、AST、HIR、LIRを経てC++20を生成します。HIRではリテラルを `Int` または `Char` として検査します。LIRは値の生成と出力を並べた一つの基本ブロックです。

処理系は [MIT](LICENSE) で配布します。生成C++に含まれるRusk提供コードには [MIT-0](LICENSE-MIT-0) も適用できます。

## テスト

`bash tests/run.sh` で出力テストを実行します。ケースを追加するときは、`tests/cases/` に同じ名前の `.rusk` と `.out` を置きます。`.rusk` にはコンパイルする Rusk ソース、`.out` には改行を含む期待どおりの標準出力を書きます。テストは生成した C++ を `g++` でビルドして実行し、出力が `.out` と一致することを確認します。
