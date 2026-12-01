# Rusk ε版

値のコピーを基本とするRuskの試作です。`let copied = original;` で得た配列は独立し、通常の関数引数も値として渡します。ファイルの実行スコープやブロック内に置いた関数が、定義位置より外側の変数を使うときは、C++で参照捕捉のラムダにし、同じ変数を読み書きします。

現在は `Int` と `Vec<Int>`、変数宣言と代入、添字、整数の加算、`wt`、ブロック、宣言済みの名前付き関数への直接呼び出しを実装しています。ローカル関数の再帰や、関数を値として返す場合の捕捉は設計対象です。

```sh
cargo run -- compile examples/copy_and_capture.rusk -o /tmp/rusk-epsilon.cpp
g++ -std=c++20 -o /tmp/rusk-epsilon /tmp/rusk-epsilon.cpp
/tmp/rusk-epsilon
```

配列の引数を更新した結果 `40`、元の配列の値 `10`、コピー側の値 `30`、外側の変数を2回更新した結果 `8` を順に出力します。

処理系は [MIT](LICENSE) で配布します。生成C++に含まれるRusk提供コードには [MIT-0](LICENSE-MIT-0) も適用できます。
