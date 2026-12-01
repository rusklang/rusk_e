# Rusk ε版

値のコピーを基本とするRuskを開発しています。最初の実装は、10進整数リテラルを一つ出力する `wt 42;` です。

```sh
cargo run --locked -- compile examples/hello.rusk -o /tmp/rusk-epsilon.cpp
g++ -std=c++20 /tmp/rusk-epsilon.cpp -o /tmp/rusk-epsilon
/tmp/rusk-epsilon
```

実行すると `42` と改行を出力します。

コンパイルは Parol で生成したパーサーで始まり、CST、AST、HIR、LIRを経てC++20を生成します。HIRでは整数リテラルを `Int` として検査します。LIRは整数の生成と出力を並べた一つの基本ブロックです。

処理系は [MIT](LICENSE) で配布します。生成C++に含まれるRusk提供コードには [MIT-0](LICENSE-MIT-0) も適用できます。
