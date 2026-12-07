# Rusk ε版

[ε 0.1.0 の対応範囲・旧版との違い・検証手順](docs/epsilon-0.1.0.md)

値のコピーを基本とするRuskを開発しています。`wt 42;` や `wt 'A';` のように、10進整数や文字を出力できます。複数の文を書けます。`let` で変数を宣言すると初期値から型が決まり、あとから同じ型の値を代入できます。

```rusk
let x = 1;
wt x;
x = 42;
wt x;
```

この例は `1`、`42` を1行ずつ出力します。同じ名前での再宣言や宣言前の変数参照はエラーになります。同梱の標準関数で実行時エラーが起きると、診断には利用者のコードの呼び出し位置が出ます。コールバック内で起きたエラーもその定義内の該当行を示します。

`Int` は符号付き64ビットです。優先順位は高い順に、単項の `-`、`*`・`/`・`%`、`+`・`-` です。同じ優先順位の二項演算子は左から結合します。`( )` で評価のまとまりを明示できます。

`Int128` は −2¹²⁷ から 2¹²⁷−1 までの符号付き整数です。`let x: Int128 = 123;` や `let x = 123i128;` と書けます。四則演算・剰余・累乗・ビット演算・比較・十進入出力に対応し、算術結果が範囲を超えるとその位置で実行時エラーになります。`Int128(n)` で `Int` から拡張し、`Int(x)` で範囲を検査して戻します。LLVM では `i128` を使い、この型を含む提出用 C++20 のコンパイルには128ビット整数拡張を持つ GCC または Clang が必要です。

`BigInt("123456789012345678901234567890")` は桁数を固定しない整数を作ります。`in x: BigInt;` は符号付き十進整数を読み、`wt x;` は十進表記を出力します。除算は負の無限大方向への丸め、ビット演算は符号を拡張した2の補数として計算します。`Int(x)` と `Int128(x)` は変換先の範囲を検査します。

`Float` は IEEE 754 binary64 です。Float 同士の累乗 `base ** exponent` は実数指数を受け取り、`**=` で更新できます。`1.25` や `2e-6` と書き、整数との変換には `Float(n)`、`Int(x)`、`Int128(x)` を使います。`wt x;` と `Str(x)` は元の値に読み戻せる短い十進表記を出力します。`format_fixed(x, n)` は小数点以下を 0〜1000 桁に丸めます。符号付きゼロ・無限大・NaN に対応し、NaN を含む通常の比較は `!=` だけが真です。`partial_cmp` はその場合に `None` を返し、`total_cmp` は符号付きゼロや NaN のビット表現も区別します。

整数除算は負の無限大方向に丸めます。剰余は `0` または除数と同符号です。たとえば `-7 / 3` は `-3`、`-7 % 3` は `2` です。`Int` の最小値を `-1` で割るとオーバーフローし、同じ組み合わせの剰余は `0` です。

Int には単項のプラスと `~`・`&`・`^`・`|`・`<<`・`>>` も使えます。シフトの優先順位は加減算より低く、比較より高くなります。比較の下に `&`、`^`、`|`、論理演算の順で続きます。負のシフト量は向きを反転します。移動量の絶対値が64以上なら左シフトは0、右シフトは符号に応じて0か-1になり、通常の右シフトも符号を保ちます。
累乗 `**` は右結合で、単項の符号より先に計算します。`0 ** 0` は1です。負の指数と範囲外の結果は実行時エラーになります。最小の `<?` と最大の `>?` はシフトより優先順位が低く、比較より高くなります。同じ型の整数、文字、真偽値、文字列、順序比較できる要素の配列で使えます。選ばれた値はコピーされ、`<?=` と `>?=` は右辺がより小さい場合・より大きい場合だけ左辺を更新します。



オーバーフローとゼロ除算は実行時エラーです。失敗した演算子のファイル名・行・列と `integer overflow` または `division by zero` を標準エラー出力に表示し、終了コード `1` で終了します。

独立した文ブロック `{ ... }` の中で宣言した変数は、そのブロック内で使えます。

同じ型の値は `==`・`!=`・`<`・`<=`・`>`・`>=` で比較できます。`Bool` は `false < true`、`Char` は ASCII の順序です。文字列と配列は辞書順で比較し、一方が他方の接頭辞なら短い方を先とします。比較の優先順位は算術演算より低く、結果は `Bool` です。`0 <= i < n` のような連鎖では、各項の値を左から一度ずつ評価し、隣接する比較が偽になった時点で終了します。`Bool` のリテラルは `true` と `false` です。`if` は条件の真偽で分岐し、選んだブロックだけを実行します。`else if` で条件を並べられます。`if` 文では `else` を省略できます。値を返す `if` 式は `let result = if flag { 1 } else { 2 };` のように書きます。`if` 式では両側に同じ型の式を1つずつ書き、選んだ側の式だけを評価します。

`!`・`&&`・`||` は真偽値を返します。`Int` と `Char` はゼロなら偽、配列と `Str` は空なら偽です。`&&` は左辺が偽、`||` は左辺が真なら右辺の評価を省きます。CST から AST への変換で、論理演算を `if` 式に展開します。

```rusk
let x = 0;
if x != 0 {
    wt 10 / x;
} else {
    wt 0;
}
```

`do { 本体 } while 条件;` は最初に本体を1回実行します。`continue` は末尾の条件へ進み、`break` はその条件を評価せずに抜けます。`do { 本体 } while 条件 else { 自然終了時の処理 }` は条件が偽になったときに `else` を実行します。

ブロック内で宣言した変数のスコープはそのブロック内です。外側の変数には再代入でき、同名の変数を内側で宣言するとエラーになります。`wt` は値を左から順に評価・出力し、項目間に空白を入れます。`wt;` は改行だけを出力します。`wr` は項目間の空白を入れて末尾の改行を省きます。`wf` は改行の直後に標準出力をフラッシュします。`Bool` の場合、`true` は `Yes`、`false` は `No` になります。

`in n: Int;` は新しい整数変数を宣言し、標準入力から空白区切りの10進整数を読みます。先頭に `+` または `-` を付けられます。入力が足りない場合、不正な整数、範囲外の整数では、宣言された名前の位置を診断して終了コード `1` で終了します。

```rusk
in a: Int, b: Int;
wt a + b;
```

この例に `3 -2` を入力すると、`1` を出力します。

既定では一括入力を想定し、読み取りのたびに出力をフラッシュしません。対話型のプログラムは、ファイル冒頭で最初の文や関数定義より前に `#interactive` を1行で書くと、入力を待つ前に出力をフラッシュします。指定の前にコメントや空行を置けます。`compile` と `transpile` の両方に適用されます。

```rusk
#interactive
wt "Enter a number:";
in n: Int;
wt n * 2;
```

`in a, b: Int;` と書けば、同じ型の変数をまとめて宣言して左から順に読み込めます。`in n: Int, a(n), b(n): Vec<Int>;` のように、長さは変数ごとに指定します。

`in flag: Bool;` は `Yes`・`true`・`1` を真、`No`・`false`・`0` を偽として読みます。大文字小文字を区別し、それ以外のトークンは `invalid boolean input` になります。`in flags(n): Vec<Bool>;` は同じ規則で n 個読みます。`Vec<Char>` の入力は空白を飛ばしながら1文字ずつ読みます。

`in c: Char;` は先頭の空白を飛ばし、ASCIIの1文字を読みます。`read_line()` は現在位置から改行までを読みます。直前のトークンに続く空白は行に含まれ、直後が改行なら空文字列を返します。末尾の LF と、行末の CR 1文字は結果から取り除きます。読み始めが EOF なら実行時エラーです。

`rd n, values(n);` は宣言済みの変数に左から順に読み込みます。この例では最初に `n` を更新し、その個数の整数で `values` を置き換えます。`rd` は スカラーと長さ指定付きの配列 に使えます。

`Str` は ASCII 文字列です。`in word: Str;` は空白を飛ばして1トークンを読み、非 ASCII の入力は実行時エラーになります。`"abc"` や `""` で文字列を作り、文字列リテラルでは文字リテラルのエスケープに加えて、JSON の `\/`・`\b`・`\f`・`\uXXXX` も使えます。`\uXXXX` は16進数4桁で ASCII の範囲を指定します。`word.len()` または `len(word)` は文字数、`word[i]` は `Char` を返します。添字は0始まりで、`-1` は末尾です。`word[i] = c` は指定位置の文字を更新します。範囲外の添字は実行時エラーになります。`wt word;` は文字列を出力します。通常の代入や引数渡しでは文字列をコピーし、`ref` 仮引数からは文字列全体を置き換えられます。

`Int()`・`Bool()`・`Char()`・`Str()` の初期値は順に `0`・`false`・NUL・空文字列です。`Str(letters)` は `Vec<Char>` の内容を独立した文字列にコピーします。`Char(text)` は長さ1の文字列を1文字に変換し、それ以外の長さなら実行時エラーになります。

`Str(n)` は整数を符号付き10進表記に変換し、`Int(text)` は文字列全体を10進整数として読みます。先頭の `+`・`-` と先頭のゼロに対応し、空白・数字以外の文字・範囲外の値は実行時エラーになります。`Str(flag)` は `"Yes"` または `"No"`、`Str(c)` は NUL を含めて長さ1の文字列です。

`contains(a, x)` は `a.contains(x)` とも書けます。配列では等しい要素を検索し、`["abc"].contains("bc")` は偽です。文字列では1文字または部分文字列を検索し、`"abc".contains("bc")` は真です。空文字列はすべての文字列に含まれます。配列の `a.find(x)` は等しい最初の要素の添字を `Some(i)` として返し、見つからなければ `None` を返します。

文字列同士、または要素型が同じ配列同士の `a + b` は独立した連結結果を返します。`a += b` は末尾に追加し、`a += a` は元の内容を2回並べます。`push_back` または `push` は文字列に1文字、配列に1要素を追加します。

`Char` に `Int` を加減すると文字が移動し、文字同士を引くとコードの差が `Int` で得られます。`Char(n)` と文字の加減算は結果が 0〜127 の範囲外なら実行時エラーになります。`Int(c)` は文字のコード、`Int(flag)` は偽なら 0、真なら 1 です。`Bool(x)` は条件式と同じ真偽変換を使います。

値がない場合は `Option<T>` を使います。`Some(value)` は値をコピーして格納し、`None::<Int>()` と `Option::<Int>()` は空の `Option<Int>` を作ります。代入先や戻り値で型が決まる場合は `None` と書けます。`value ?? fallback` は空の場合だけ右辺を評価します。`value?!` と `value.unwrap()` は中身をコピーして取り出し、空ならその位置で実行時エラーになります。

独自型でも `x ?? fallback` を使えます。`__coalesce_test__(x) -> Bool` が真なら `__coalesce_value__(x)` を呼び、偽なら右辺を評価します。左辺の式は1回だけ評価します。`x?!` は独立したフック `__unwrap__(x)` を呼びます。フックの引数と戻り値にも通常のコピーと `ref` の規則が適用されます。


```rusk
let scores: Vec<Int> = [];
while let Some(n) = try_read::<Int>() { scores.push_back(n); }
if let Some(i) = scores.argmax() { wt i, scores[i]; }
```

`if let` は式としても使えます。たとえば `let first = if let Some(i) = scores.argmax() { scores[i] } else { 0 };` は空配列に既定値を与えます。`for let Some(n) in values if n > 0 { wt n; }` は存在する正の値だけを出力します。パターンには `Some(Some(n))` のような入れ子や、`Some(0)` のような定数も書けます。ガードはパターンが一致した場合だけ評価し、取り出した値はガードと本体で使えます。ガードが偽のとき、`for let` は次の要素へ進み、`while let` は自然終了して `else` を実行します。

`match` は対象を一度評価し、上から順にパターンとガードを調べます。最初に両方が成立した分岐だけを実行します。ガードのない分岐で全ての値を扱う必要があります。たとえば次の式は、入力がなかった場合も扱います。

```rusk
let label = match try_read::<Int>() {
    Some(n) if n > 0 => "positive",
    Some(_) => "zero or negative",
    None => "end of input",
};
wt label;
```

式の各分岐は同じ型の値を返します。文として使う場合は各分岐を `{ ... }` で囲み、その中で `return`・`break`・`continue` を使えます。パターンで取り出した値は分岐ごとにコピーされます。

パターンの `Some(0 | 1)` は `Some(0)` と `Some(1)` の両方に一致します。式の `let x = Some(0 | 1);` ではビット OR を計算して `Some(1)` を作ります。`Some(None) | None` のようにパターン全体を並べることもできます。各候補は同じ名前を同じ型で束縛します。複数の候補が一致しても、ガードは最初に一致した候補について一度だけ評価します。ガードが偽なら次の分岐へ進みます。このパターンは `if let`、`while let`、`for let`、`let ... else` にも書けます。

`let Some(value) = item else { return fallback; };` では、成功後は同じブロックの残りで `value` を使えます。不一致時の `else` は `return`・`break`・`continue` などでその先への実行を打ち切る必要があります。取り出した配列はコピーされます。

`try_read` は `Int`、`Char`、`Bool`、`Str` に対応します。空白を読み飛ばして入力の終端に達すると `None` を返し、指定の型で読めないトークンは通常の入力と同じエラーになります。配列の `min()`・`max()` は値、`argmin()`・`argmax()` は最初にその値が現れた位置を返し、空の場合はすべて `None` を返します。

配列の要素には `Int`、`Bool`、`Char`、`Str`、構造体、配列、`Option<T>` を使えます。`[1, 2, 3]` は要素を順に並べ、`[false; n]` は同じ値で指定個数の要素を初期化します。`let flags: Vec<Bool> = [];` のように型を指定して空の配列を作れます。空配列は代入先・仮引数・戻り値や同じ式の他の配列から要素型を決定し、手がかりのない `let xs = [];` は従来どおり `Vec<Int>` になります。

タプルには2個以上の値をまとめられます。型は `(Int, Str)` または `Tuple<Int, Str>` と書きます。添字は範囲内の非負整数リテラルです。各要素はコピーされ、分解した変数を更新しても元のタプルは変化しません。比較は要素ごとの演算に従い、出力時は各要素を空白で区切ります。

```rusk
let rows = [(2, "b"), (1, "a")];
rows.sort();
for (key, word) in rows { wt key, word; }
let (key, word) = rows[0];
rows[0][1] = "updated";
wt word, rows[0][1];  // a updated
```

`in rows(n): Vec<(Int, Str)>;` は各組を左から順に読み取ります。入れ子のタプル、`rd`、`try_read::<(Int, Str)>()` にも対応します。分解代入文 `(a, b) = (b, a);` は右辺を一度評価してコピーし、各代入先を左から更新します。`fn __read__() -> T` を定義すると、`in`・`rd`・`try_read` が入力先の型に対応する関数を選びます。タプル全体に定義があるとその関数を使い、それ以外は各フィールドを左から読み取ります。

構造体はフィールドの型を宣言し、初期化時にすべてのフィールドを名前で指定します。初期化式は記述順に評価します。構造体を代入したり通常の引数に渡したりすると、入れ子の構造体や配列もコピーします。呼び出し元の値を変更する関数には `ref` を付けます。

```rusk
struct Point { x: Int; y: Int; }
fn shift(ref p: Point, dx: Int) { p.x += dx; }
let a = Point { y: 3, x: 2 };
let b = a;
shift(b, 5);
wt a.x, b.x; // 2 7
```

型引数を持つ構造体は `struct Box<T> { item: T; }` と宣言し、`Box::<Int> { item: 7 }` で初期化します。`fn unbox<T>(box: Box<T>) -> T { return box.item; }` のような関数では引数から `T` を推論します。`Box<Int>` と `Box<Str>` は異なる型で、フィールドを持たない `struct Tag<T> {}` でも型引数を区別します。`Vec<Node<T>>` を介する再帰構造体も使えます。

配列フィールドは `node.children.push_back(child)` や `rows[i].pop_back()` で直接更新できます。添字は引数より先に一度だけ評価します。引数の評価が配列を置き換えた場合は、確定済みの添字を新しい配列でも検査してから更新します。

座標圧縮は `let c = Compress([40, 10, 40]);` と書きます。`c.ids([40, 10, 40])` は `[1, 0, 1]`、`c[0]` は `10` を返します。番号は `sort` と同じ全順序で決まり、`bisect_left(x)` と `bisect_right(x)` はそれぞれ x 未満・x 以下の登録値の個数を返します。`id(x)` に未登録の値を渡した場合や、負の番号・範囲外の番号で逆引きした場合は実行時エラーです。構築後に入力や逆引きした値を書き換えても、表は変わりません。

`slice(source, left, right)` は半開区間を保持します。`Vec`、`IntArray`、`Deque`、固定長の `Array` を受け取り、区間を省くと全体を選びます。0.2 では所有元をコピーするので、`view[0] = x` はそのスライスだけを更新します。呼び出し元の列を更新する関数には `ref` で元の列を渡してください。`readonly_slice` は添字代入できない読み取り専用のコピーを返します。`copy_to_vec()` は区間の要素を取り出します。0.1 の共有ビューと `Slice.version` に依存するコードは `--compat=0.1` で実行できます。

同じキーを複数格納するには `MultiSet::<T>()` を使います。`len()` は重複を含む要素数、`count(key)` はそのキーの個数です。`erase_one(key)` は削除できたかを返し、`erase_all(key)` は削除した個数を返します。比較で同順位になる要素は挿入順に走査できます。

区間和には `FenwickTree(values, zero)` と `SumSegTree(values, zero)` を使えます。`fw.apply(i, delta)` は一点加算、`seg.set(i, value)` は一点更新です。どちらも `prod(left, right)` で半開区間の集計を返します。`SumSegTree` は結合順を保つため、文字列の連結も扱えます。独自の構造体では加算を `__add__`、Fenwick 木で使う減算を `__sub__` で定義します。木のコピーを更新しても、元の木には影響しません。

`SegTree(values, identity, operation)` は結合的な演算を受け取り、半開区間の集計と `max_right`・`min_left` による境界探索に使えます。`PriorityQueue(values, compare)` は `compare(a, b)` が真のとき `a` を優先します。例えば整数の最小値から取り出すには `PriorityQueue(values, (a: Int, b: Int) => a < b)` と書きます。

`SegTree` は `Vec<T>` と `ValueArray<T>` の両方を受け取ります。`LazySegTree(values, identity, identity_action, operation, mapping, composition)` は半開区間に対する `apply_range(left, right, action)` を提供します。`mapping(action, total, length)` は作用後の集計値、`composition(newer, older)` は古い作用の後に新しい作用を適用した結果を返します。`get` と `prod` も遅延タグを子に伝播するため、木を変数に格納して呼び出します。

`PersistentSegTree(values, identity, operation)` は各版を保持できるセグメント木です。`let next = base.updated(i, value);` は根から更新位置までのノードだけを新しく作り、残りを元の版と共有します。各版を `get(i)` や `prod(l, r)` で読み取れます。要素と演算が定数時間なら、初期構築は O(n)、一点更新・区間クエリは O(log n) です。

`rerooting_dp(tree, identity, initial, merge, along, at_vertex)` は、すべての頂点を根とした DP の値を返します。辺の状態を追加順で合成し、頂点の状態と辺の状態に別の型を使えます。`rerooting_dp_with_edges` は各辺を切った両側の値も返します。

独自の型では、たとえば `fn __mul__(a: Box, b: Int) -> Box` で `a * b` の結果を定義できます。単項の符号、ビット演算、シフト、最小・最大も対応する演算フックを呼びます。`if x` は `__bool__(x)`、`!x` は定義されていれば `__not__(x)` を呼びます。標準の真偽変換・否定関数も、`[0, 3].map(__bool__)` のようにコールバックとして渡せます。0.2 では `ValueArray` は空のとき偽で、`__bool__` だけを定義した型に対する `!x` はその結果を反転します。

ハッシュ辞書と集合は `Dict::<K,V>()`、`Set::<K>()` で作ります。`get(key)` は未登録なら `None` を返します。辞書の添字読み出しは未登録なら既定値を追加するため、`counts[word] += 1;` で出現回数を数えられます。複合代入はキーと現在値を一度ずつ取得し、右辺を評価してから結果を書き戻します。取得値と走査開始時の内容はコピーされます。独自のキーには整合する `__hash__` と `__eq__` を定義します。

整列辞書は `let d = OrderedDict::<Int, Str>();` で作ります。`set`、`erase`、`get`、`lower_bound`、`upper_bound` はキー数に対して O(log n) 回の比較を行います。`get` は不在なら `None` を返し、添字で不在のキーを読むと値型の既定値を登録します。取得した値はコピーです。`for (key, value) in d` は走査開始時の内容をキーの昇順に返します。

`OrderedSet::<K>()` はキーを昇順で走査できます。挿入と削除は O(log n)、最小値の取得は O(1) です。`Counter(values)` はキーの個数を数え、`mode()` は最頻のキーと個数を返します。同数なら小さいキーを選びます。`MexUpdate(values)` は `set(position, value)` で配列の1要素を O(log(n+1)) で更新し、`mex()` で未出現の最小の非負整数を O(1) で返します。

`Deque::<T>()` は空の両端キューを作り、`Deque(values)` は配列の要素をコピーします。`push_front`・`push_back` は償却 O(1)、`pop_front`・`pop_back`、添字での読み書きは O(1) です。負の添字は末尾から数えます。`front()` と `back()` は要素のコピーを返し、たとえば先頭の更新には `q[0] = value;` を使います。`for x in q` は走査開始時点の要素を順に返します。

二次元では `PrefixSum2D(grid).prod(top, left, bottom, right)` で半開区間の長方形の和を求めます。`Imos2D(height, width)` に `add(top, left, bottom, right, value)` で長方形への加算を登録し、`build()` でその時点の盤面を独立した二次元配列として取得できます。整数以外の型では、どちらのコンストラクターにも最後の引数に加算の単位元を渡します。

標準の `UnionFind` と `RollbackUnionFind` は `uf.unite(a, b)` で集合を併合します。`let checkpoint = uf.snapshot();` と `uf.rollback(checkpoint);` で後者の状態を復元できます。ε は併合時の頂点番号を履歴にコピーします。0.1.1 は引数との共有が残り得るため、両版で使うコードで併合後に頂点変数を書き換える場合は `uf.unite(copy(a), copy(b))` と書けます。

列挙型は `enum Event<T> { Stop, Data(T), Pair(Int, T) }` のように宣言します。`Event::Pair(2, "ok")` は `Event<Str>` です。型を決める情報がない場合は `Event::<Str>::Stop` と書けます。`match event { Stop => 0, Data(_) => 1, Pair(n, _) => n, }` の各分岐では、その variant の値を取り出せます。コンパイラーは未処理の variant、到達不能な分岐、引数の個数と型を検査します。列挙型を代入・引数渡しすると中の配列もコピーされます。呼び出し元の列挙値を更新する関数には `ref` 引数を使います。

構造体のパターンはフィールド名で照合します。`Point { x: 0, y }` は `x` が 0 のとき `y` を束縛し、`Point { y, .. }` は残りのフィールドを読み飛ばします。タプルや列挙型の中にも書けます。`Unit` の値には `()` が一致します。

`a <=> b` は三方比較です。結果の型は `Ordering` で、値は `Ordering::Less`、`Ordering::Equal`、`Ordering::Greater` のいずれかです。`wt 2 <=> 3;` は `Less` と改行を出力します。`Int`・`Int128`・`Char`・`Bool`・`Str`・`Ordering` と、全順序を持つ要素からなる配列・タプルに対応します。配列・タプルは先頭から順に各要素の `<=>` を一度ずつ呼び、最初に差が付いたところで比較を終えます。タプルに `Float` が含まれる場合は、`total_cmp` で比較規則を明示できます。`1 + 2 <=> 3 == Ordering::Equal` は真です。`a <=> b <=> c` はコンパイルエラーになります。

独自の列挙型には `fn __cmp__(a: State, b: State) -> Ordering` で三方比較、`fn __write__(s: State)` で出力を定義できます。`wt` が区切りと改行を挿入するので、出力関数は `wr` か `__write__` で値だけを書きます。

独自型の比較では、たとえば `a < b` に適用できる `__lt__` があればそれを使います。大小比較の専用関数がないときは `__cmp__(a, b)` を一度だけ呼びます。`a < b <= c` は各項を一度だけ評価し、最初の比較が偽なら `c` を評価しません。配列の大小比較は要素の `<` による辞書順です。配列の `<=>` と標準の `sort` は要素の三方比較に従います。

型に別名を付けるには `type Rows = Vec<Vec<Int>>;` と書きます。型注釈、関数の引数・戻り値、明示的な型引数で `Rows` を使えます。同じブロック内では宣言前から有効で、右辺の型名は宣言位置で解決します。ジェネリック関数内では `type Item = T;` のように型パラメーターを参照できます。

関数や構造体では `<M: Int>` と `<B: Bool>` でコンパイル時の値を受け取れます。`Flag<true>` と `Flag<false>` は異なる型で、真偽値と整数は交換できません。`ModInt<7>` と `ModInt<11>` は別々の型になり、異なる法の値同士の演算はコンパイルエラーになります。`ModInt::<7>(-1)` は 6、`Combinations::<7>(5).choose(5, 2)` は 3 です。法と引数には符号付き64ビットの整数を使えます。剰余整数の構築には 2 以上の法、組合せの前計算には素数の法とそれ未満の上限が必要です。

`PotentializedUnionFind(n, identity, combine, inverse)` は群の積と逆元を関数またはラムダで受け取ります。`constrain(u, v, delta)` は併合の成否と矛盾を区別し、`diff(u, v)` は同じ成分なら相対ポテンシャルを返します。

`ValueArray<T>` は `Vec<T>` と区別される配列型で、`IntArray` は `ValueArray<Int>` の別名です。`ValueArray(xs)` で既存のベクターから作り、`a.to_vec()` でベクターに戻せます。どちらの変換でも入れ子の要素までコピーします。`a[i]` と `a.get(i)` で読み出した値は独立したコピーです。更新には `a.set(i, value)` を使います。たとえば旧版の `a[-1] := x;` は `a.set(-1, x);` と書けます。`in a(n): IntArray;` と `wt a;` は整数を空白区切りで読み書きします。

`Array<T,N>` は長さを型に含む固定長配列です。`Array::<Int,3>([1,2,3])` または `Array::<Int,3>(0)` で作れます。長さの違う配列の代入はコンパイルエラーです。ベクターから作る場合は実行時に長さを検査します。代入、添字からの読み取り、イテレーターはそれぞれ値をコピーします。添字への代入と `set` で元の配列を更新できます。

`BitVec("00101")` は長さを実行時に決めるビット列、`Bits::<5>("00101")` は長さを型に含むビット列です。どちらも64ビット単位で格納し、文字列の右端が添字 0 です。ビット演算・シフト・`count`・`any`・`all`・`none` が使えます。`to_vec()` と `for` は添字 0 から順に `Bool` を返します。

`in words(h): Vec<Str>;` は空白区切りの文字列を h 個読みます。`in grid(h, w): Vec<Vec<Int>>;` は h 行 w 列の整数を行順に読みます。各次元の長さは左から一度ずつ評価し、読み込み前にすべての長さを検査します。`grid[i][j] += 1;` で要素を更新できます。`let copy = grid;`、反復リテラル、配列への追加では、内側の配列や文字列も独立してコピーします。入れ子配列の比較は各階層での辞書順です。

`a.len()` は長さ、`a.is_empty()` は長さがゼロかどうかを返します。`Vec<T>` では `a[i]` で要素を読み、`a[i] = x` で更新します。添字は0始まりで、`-1` は末尾です。配列の代入と通常の引数渡しでは値をコピーします。`a.push_back(x)` と `a.pop_back()` は末尾への追加と末尾の取り出しで、短い名前の `push` と `pop` も使えます。空の配列からの取り出しは実行時エラーです。`wt` は各要素を空白区切りで出力します。たとえば `wt ['a', 'b'];` は `a b` と改行を出力します。

```rusk
in n: Int, values(n): Vec<Int>;
let total = 0;
for value in values {
    total += value;
}
wt total;
```

`for x in values` は開始時に式を一度評価し、その時点の全要素を順番に走査します。配列では各要素をその型でループ変数にコピーします。`Str` を走査すると `Char` を取り出せます。本体で元の配列に値を追加しても、走査する要素は開始時のままです。旧版でループ変数への代入を使って配列を更新していた箇所は、`for i in 0..values.len() { values[i] += 1; }` のように添字を使います。

`while` は条件の真偽を反復ごとに評価します。条件が `true` の間だけ本体を実行します。本体のローカル変数は各反復で宣言し直され、外側の変数は再代入できます。`loop` は無条件に反復します。`break;` と `continue;` は最も内側のループに作用します。`for i in a..b` は両端を左から一度ずつ評価し、`a` 以上 `b` 未満の整数を昇順で走査します。`while` と `for` の `else` は自然終了したときだけ実行します。

`outer: for i in 0..n { ... }` のようにループに名前を付けると、内側から `break outer;` でそのループを抜け、`continue outer;` で次の反復へ進めます。途中で抜けたループの `else` は実行しません。`do` の本体からそのループへ `continue` すると末尾の条件を評価します。ラベルは変数と同じ名前を使えます。有効範囲はループの本体で、自身の `else` の中では外側のラベルを使えます。

`rep n { ... }` は本体を n 回実行します。`rep i, n` は 0 から n 未満、`rep i, a, b, step` は a から b 未満を正の step 刻みで走査します。step を省くと 1 です。`rrep i, ...` は同じ添字列を逆順に走査します。端点と刻みは開始時に左から一度ずつ評価し、空範囲でも刻みが 0 以下なら実行時エラーになります。自然終了時の `else`、`break`、`continue` は `for` と共通です。

`let r = lo..hi;` で半開区間を変数に保存できます。`r.step_by(n)` は正の刻み幅で進み、`reversed()` で実際に含まれる最後の値から逆順に走査します。いずれも範囲の長さにかかわらず一定のメモリで動作します。

`map`、`filter`、`enumerate`、`zip` は値を取り出すときに計算します。`enumerate(source, start)` の開始位置は省略すると 0 です。`zip` は左右の長さが異なる位置で実行時エラーになります。`to_vec()` で残りを配列にでき、走査状態をコピーするとその位置から別々に進めます。

`sort_by_key` は各要素のキーを入力順に一度だけ計算し、同じキーの要素の順序を保ちます。`sort_by_comp` は比較関数で安定ソートし、`partition` は述語を満たす要素を元の順番で前に集め、後半が始まる添字を返します。

```rusk
in a: Int, b: Int;
while b != 0 {
    let r = a % b;
    a = b;
    b = r;
}
wt a;
```

非負整数 `48 18` の最大公約数は `6` です。`48 0` の場合は本体を一度も実行せず `48` を出力します。

関数はトップレベルで定義し、引数の型と、戻り値がある場合はその型にはスカラー型・配列型・型パラメータを指定します。関数の宣言順にかかわらず呼び出せ、再帰も使えます。同名関数は引数の個数と型で選び、メソッド形式では受け手を第1引数に含めます。戻り型や `ref` の有無だけが違う宣言は呼び出すと曖昧になります。複数の配列型に合う `[]` を渡す場合は、型を明示した変数を使います。関数のローカル変数と仮引数は関数内で有効です。

関数宣言の `*` より後は名前付き専用引数です。たとえば `fn width(v: Vec<Int>, *, left: Int = 0, right: Int = v.len()) -> Int { return right - left; }` に対して、`width([1, 2, 3], left: 1)` は `2` を返します。位置引数と名前付き引数の式は呼び出しに書いた順に1回ずつ評価し、次に省略された既定値を宣言順に評価します。既定値は宣言上それより前の引数を参照できます。既定値のない名前付き引数は必須です。メソッド形式、関数値、ジェネリック関数、`in` と `rd` の読取引数でも同じ規則を使います。

`fn identity<T>(x: T) -> T { return x; }` のように型パラメータを宣言できます。`identity("abc")` は引数から `T = Str` を推論し、`identity::<Vec<Int>>([])` は型を明示します。戻り値だけに現れる型も、代入先などの期待型から推論できます。同名の候補が複数あれば、型パラメータを含む仮引数の個数が最少のものを選びます。同数ならコンパイルエラーです。ジェネリック関数でも通常の引数はコピー渡しで、呼び出し元を更新する仮引数には `ref` を付けます。

関数名を変数に代入したり、関数に渡したりできます。オーバーロードや型パラメーターは呼び出した場所の引数型・期待型で解決します。`let f = offset::<3>;` のように型引数や値引数を指定して関数値を取得すると、`f(x)` と呼ぶたびにその指定を使います。型付きの式ラムダは `(x: Int) => x + offset` と書けます。外側の変数はラムダ作成時の値をコピーするので、あとで `offset` を更新しても、このラムダの結果は変わりません。呼び出し元の変数を更新する場合はラムダの仮引数に `ref` を付けます。

```rusk
let minimum = 3;
let accepts = (x: Int) => x >= minimum;
wt any([1, 4], accepts);                         // Yes
wt fold([1, 2, 3], 0, (a: Int, b: Int) => a + b); // 6
```

```rusk
fn increment(x: Int) -> Int {
    x = x + 1;
    return x;
}

let n = 4;
wt increment(n);
wt n;
```

引数は左から順に評価し、通常の引数はその時点の値をコピーして渡すので、この例は `5`、`4` を出力します。戻り値の型を指定した関数は、すべての経路で値を `return` するか、処理を続ける必要があります。本体の末尾まで到達する経路があるとコンパイルエラーになります。

仮引数に `ref` を付けると、呼び出し元の変数を関数内で更新できます。呼び出しは通常と同じ `f(x)` の形で書き、渡し方は仮引数の宣言で決まります。

```rusk
fn bump_first(ref values: Vec<Int>) -> Int {
    values[0] = values[0] + 1;
    return values[0];
}

let values = [4, 9];
wt bump_first(values);
wt values;
```

この例は `5` と `5 9` を出力します。`ref` に渡せるのはスカラーまたは配列の変数名です。配列要素や式を直接渡したり、同じ変数を一度の呼び出しで複数の `ref` 仮引数に渡したりするとエラーになります。同じ変数を通常の引数にも渡すことはできます。`ref` 仮引数を別の関数の `ref` 仮引数に渡すと、元の変数への参照が引き継がれます。戻り値には独立した値が返ります。

ブロック式は `let x = { let n = 3; n * 2 };` のように書けます。末尾式にセミコロンを付けると値を破棄し、ブロックは `Unit` になります。ブロックの外に返した値も通常どおりコピーされます。引数や配列の要素を評価中に `return` や `break` を実行すると、後続の式は評価されません。

`-> 型` を省いた関数の呼び出しと空のブロック式 `{}` は、どちらも `Unit` の値になります。`-> Unit` と明記することもできます。これらの関数は本体の末尾か `return;` で戻ります。`Unit` は変数や配列に格納でき、関数に渡せます。標準の出力・等値比較・真偽変換は定義されていません。`f(x);` は呼び出し文です。値を返す関数も呼び出し文で実行でき、戻り値は破棄されます。

```rusk
fn swap(ref a: Int, ref b: Int) {
    let tmp = a;
    a = b;
    b = tmp;
}

let x = 1;
let y = 2;
swap(x, y);
wt x, y;
```

この例は `2 1` を出力します。

代入の結果を値として使うときは、`let y = (a[i] += 2);` のように括弧で囲みます。`x = y = 3;` は右から代入します。結果は書き込んだ値のコピーなので、以後 `y` を変更しても `a[i]` は変わりません。分解代入でも各要素の結果を左からコピーします。たとえば `let p = ((x, x) = (4, 7));` の後は `p == (4, 7)` で、`x` は 7 です。

構造体の代入は `__assign__(ref target: T, value: T)`、複合代入は `__iadd__` などの関数で定義できます。更新関数の戻り値は `Unit` です。`+=` に専用の更新関数がない場合は `__add__` の結果を代入します。

配列の添字代入は右辺の評価前に添字を確定します。右辺で参照渡しを通じて配列を置き換えた場合、その添字で新しい配列に代入し、範囲外なら実行時エラーになります。

Int の変数と Vec<Int> の要素には `+=`・`-=`・`*=`・`/=`・`%=`・`**=`・`&=`・`^=`・`|=`・`<<=`・`>>=` を使えます。複合代入では、左辺の添字を一度だけ確定して元の値を読み、その後に右辺を評価します。`<?=` は右辺がその値より小さいとき、`>?=` は大きいときだけ書き込みます。右辺が配列を置き換えた場合は、書き込みの直前に確定済みの添字をもう一度検査します。

```sh
cargo build --release --locked
target/release/rusk --version
target/release/rusk compile examples/hello.rusk -o /tmp/rusk-epsilon
/tmp/rusk-epsilon
```

`compile` は Clang を呼び出して実行ファイルを作ります。`-o` を省略した場合は作業ディレクトリに `a.out`（Windows では `a.exe`）を作ります。使用する Clang は環境変数 `CLANG` で指定できます。LLVM IR を自分でリンクする場合、Linux では `clang program.ll -lm -o program` として累乗に使う数学ライブラリもリンクできます。最適化レベルは `-O0` と `-O2` から選べます。省略時は `-O2` です。

`transpile` の出力形式は `--target` で指定します。`llvm-ir` が既定値です。`cpp` は標準ライブラリだけでビルドできる単一の C++20 ソースを生成します。`-o` を省略すると標準出力に書き出します。`transpile` の実行に Clang は不要です。

C++ の先頭には、コンパイラの版・公開元・ビルド時の Git リビジョンと変更の有無、および読み込んだ各入力ファイルの名前と全文を記録します。`--compact` は元ソースを JSON のみにして、生成コードの空行と字下げを省きます。Rusk プログラムからも `compiler_version()`、`compiler_source_url()`、`compiler_revision()`、`compiler_modified()` でビルド情報を取得できます。Git 情報のないソース配布では後二者は `None` です。


```sh
cargo run --locked -- transpile examples/hello.rusk --target llvm-ir -o /tmp/rusk-epsilon.ll
cargo run --locked -- transpile examples/hello.rusk --target cpp --compact -o /tmp/rusk-epsilon.cpp
c++ -std=c++20 -O2 /tmp/rusk-epsilon.cpp -o /tmp/rusk-epsilon-cpp
```

最初の例の実行ファイルは `42` と改行を出力します。`examples/character.rusk` を使うと `A` と改行を出力します。

文字リテラルは単引用符で囲みます。ASCII文字1個、またはエスケープ `\n`、`\r`、`\t`、`\0`、`\\`、`\'`、`\"` を指定できます。改行文字は `\n` で書きます。

コンパイルは Parol で生成したパーサーで始まり、CST、AST、HIR、LIR を経てテキスト形式の LLVM IR を生成します。CST ではキーワードや区切り記号を保持し、各構文ノードのバイト範囲から元ソースを参照できます。空白とコメントも元ソースに残ります。HIR では変数の名前解決と型検査を行います。LIR は関数・基本ブロック・型付きローカル変数を持ちます。ローカル変数は再代入でき、比較結果の `Bool` は条件分岐で使います。`Write` は `Char` を1文字出力し、LLVM IR では1回の `putchar` 呼び出しになります。

整数リテラルを直接出力する場合は HIR から LIR への変換で10進の各桁に展開します。整数変数の場合は LIR の内部関数を呼び出し、実行時に符号なしの除算と剰余で桁を取り出して、上位桁から出力します。`wt` の末尾の改行は呼び出し元の `Write` で出力します。

処理系は [MIT](LICENSE) で配布します。生成した LLVM IR や C++20 ソースに含まれる Rusk 提供コードには [MIT-0](LICENSE-MIT-0) も適用できます。

## Linux x86-64 用の配布候補

Python 3.12 以上、Git、Cargo・rustc（標準ライブラリのライセンスを含む rust-docs）、Clang、C++20 コンパイラを使います。次のコマンドは ε のコミット済み HEAD と、指定したローカルリポジトリにある 0.1.1 の固定コミット `053343c` をクリーンな作業コピーに展開してビルドします。Cargo の依存がキャッシュ済みなら `--offline` を追加できます。

```sh
python3 tools/candidate.py ../rusk/target/rusk_c
```

`target/candidates/` に検証済みのアーカイブと対応する `.sha256` ができます。配布先では同じディレクトリで `sha256sum -c <アーカイブ名>.sha256` を実行してから展開し、`rusk` と `rusk-0.1` を同じ場所に置きます。`candidate.json` に両コンパイラのコミット・版・SHA-256 とビルドに使った Rust の情報、`THIRD-PARTY-LICENSES/` に双方の依存ライセンスを収録します。作成時の検証では、展開先の `rusk compile`、単一 C++20 出力、`rusk --compat=0.1 compile` で同じ入力を処理し、互換経路の生成コードも旧版の直接実行と照合します。さらに固定した 0.1.1 の `tests/cli.rs` をそのままビルドし、両方のビルド用チェックアウトを取り除いてから、展開済みの `rusk --compat=0.1` に対して通常・無最適化の両設定で実行します。

配布候補の互換経路で旧回帰を一括検証するには次を実行します。元の 0.1.1 の Rust テストをビルドし、結合テストから呼ぶ CLI を、展開した候補の `rusk --compat=0.1` に向けます。単体テストと Python テストは固定した 0.1.1 のチェックアウトで実行します。通常は除外される AtCoder のケースも含め、ケース名を台帳と照合します。失敗した結合テストは固定版の CLI でも再実行し、それぞれのログを保存します。

```sh
python3 -B tests/legacy_package.py /path/to/rusk-c-0.1.1 /path/to/candidate.tar.gz --resume
```

`legacy_package.py` は配布物の SHA-256 ごとに `results.json`（各テスト）と `summary.json`（件数と失敗内容）を保存します。失敗は固定版の直接実行で再検査し、アサーションの位置とメッセージを照合します。既定では固定版でも同じ失敗があれば終了コードに反映します。配布候補で `--match-pinned-baseline` を指定すると、通常・最適化無効それぞれの合格件数、失敗したテスト名、固定版で再現した診断が記録とすべて一致した場合に成功します。最初の全件実行の集計を `compatibility/0.1.1/package-regressions.json` に収録しています。通常設定は979/983件、最適化無効の追加検査は568/574件が成功し、失敗した全件で固定版の診断と一致しました。

配布候補の互換経路を ASan・LSan・UBSan で検査するには、`python3 -B tests/legacy_sanitizers.py /path/to/rusk-c-0.1.1 /path/to/candidate.tar.gz` を使います。固定版のメモリ検査103件と、別の旧回帰で検証していた言語機能のサンプル1件を実行し、旧版の検証用ソース49本をすべて含むことを確認します。同じソースの複数入力は1度コンパイルした実行ファイルで検査します。結果は `target/legacy-regressions/<アーカイブのSHA-256>/sanitizers.json` にケース番号・元ソース名とともに保存します。候補 `f6c9ff0` では104件すべてが成功しました。

ログは `target/legacy-regressions/<アーカイブのSHA-256>/` にあります。`--resume` は同じアーカイブで全件の成功を確認できるスイートを再利用します。 全スイートの終了後、同じ場所の `results.json` に個別ケースの成否と失敗ケースの固定版での結果を記録します。

## テスト

`bash tests/run.sh` で入出力と実行時エラーをテストします。`tests/cases/<名前>/` に `main.rusk` と、ケースごとの期待標準出力 `<ケース名>.out` を置きます。たとえば GCD は `tests/cases/gcd/main.rusk` と `both_nonzero.out` などを使います。

- 標準入力が必要なら、同じケース名の `.in` を置きます。省略時は空の標準入力を渡します。
- 実行時エラーを期待するなら、同じケース名の `.err` に期待標準エラーを書きます。読み込み先の絶対パスにはリポジトリの位置を表す `@ROOT@/` が使えます。終了コード `1` も照合します。`.err` の省略時は、標準エラーが空で終了コードが `0` であることを確認します。
- `.out` には改行を含む期待標準出力を書きます。標準出力が空なら空ファイルを置きます。

各 `main.rusk` を `compile`、`compile -O0`、`transpile` 経由で実行ファイルにし、それぞれを同じディレクトリ内の全ケースに使います。

`rusk_c` 0.1.1 から移植した統合テストもあります。反復は添字範囲で書き、格子最短路・最長共通部分列・剰余累乗の例では、旧版と同じ標準関数を呼び出して結果を照合します。

| 移植元 | ε 版のテスト |
|---|---|
| `verification/library_checker/static_range_sum.test.rusk` | [累積和](tests/cases/static_range_sum/main.rusk) |
| `verification/aoj/alds1_4_b.test.rusk` | [二分探索](tests/cases/binary_search/main.rusk) |
| `verification/aoj/dpl_1_a.test.rusk` | [硬貨の最小枚数](tests/cases/coin_change/main.rusk) |
| `examples/algorithms/pow_mod.rusk` | [剰余累乗](tests/cases/modular_power/main.rusk) |
| `verification/aoj/alds1_10_c.test.rusk` | [最長共通部分列](tests/cases/longest_common_subsequence/main.rusk) |
| `examples/algorithms/grid_bfs.rusk` | [グリッド BFS](tests/cases/grid_bfs/main.rusk) |

### 旧版との実行性能比較

`python3 tests/verify.py benchmark --reference /path/to/rusk-c-0.1.1` は、同じ入力を ε の移植済みプログラムと固定した 0.1.1 の元プログラムに与えます。コンパイルは計測前に行い、各実行の出力を入力から計算した正答と照合します。旧版のチェックアウトにはビルド済みの `target/release/rusk` が必要です。UnionFind は131,072頂点を段階的に併合し、各併合の直前と直後の連結判定を含む393,213クエリで計測します。

下表の最初の4行は ε の `c8bf973`、ABC177 E は `7bf9caa` 時点と 0.1.1 の `053343c` の比較です。各セルは実行時間（ms）とピーク RSS（MiB）を表します。Ubuntu 26.04.1、Ryzen AI 9 HX 370、Clang 21.1.8、G++ 15.2.0 を使用し、各経路を一度ウォームアップした後、順番を交替して 5 回測定した中央値です。両版の C++20 出力は同じ G++ の `-O2` でビルドしました。

| プログラムと入力 | ε LLVM `-O0` | ε LLVM `-O2` | ε C++20 | 0.1.1 C++20 |
|---|---:|---:|---:|---:|
| 累積和（100 万要素・50 万クエリ） | 102.0 / 16.7 | 59.5 / 16.7 | 56.2 / 19.4 | 213.7 / 95.2 |
| 二分探索（100 万要素・100 万クエリ） | 328.8 / 16.5 | 154.0 / 16.5 | 162.3 / 18.6 | 669.4 / 95.1 |
| 格子 BFS（1200 × 1200、壁なし） | 60.6 / 38.8 | 25.6 / 38.8 | 44.4 / 46.0 | 606.1 / 202.9 |
| UnionFind（131,072頂点・393,213クエリ） | 36.1 / 3.4 | 14.6 / 3.4 | 13.6 / 5.5 | 51.6 / 9.6 |
| ABC177 E（200,000要素・最大値999,983） | 57.5 / 25.8 | 26.5 / 25.8 | 31.4 / 23.8 | 112.6 / 21.5 |

ABC177 E の入力は100万以下のすべての素数を1回ずつと、残りを埋める1からなります。すべて互いに素なので全20万要素の素因数分解を実行します。ε 解答は既出の素因数を `Vec<Bool>`、旧解答は `BitVec` に記録します。

### 0.2.0 への移行検証

コピーと参照渡し、C++ extern、コマンドの違いは[0.2 への移行ガイド](docs/migration-0.2.md)を参照してください。旧版 `rusk_c` 0.1.1 の API、演算子、仕様への参照、検証ソースを [互換性台帳](compatibility/0.1.1/) に保存しています。レビュー結果とテスト根拠は `evidence.json` に登録します。同一ソースで意図的な仕様差を検証するケースは、旧版に固有の期待出力・診断をケースディレクトリ内の `v0.1/` に置きます。レポートには標準 API の公開・内部別と、検証ソースのジャッジ・回帰スイート別の内訳を表示します。未登録の項目は `pending` として数え、現行の処理系に該当する機能がすでにある場合も、確認が済むまでは未確認として扱います。

```sh
python3 tests/compatibility.py report
python3 tests/compatibility.py check /path/to/rusk-c-0.1.1
```

`check` にはコミット `053343c923d511be2cb94cc07d18a0c5c71cb151` のチェックアウトと、そのチェックアウトでビルドした `target/release/rusk` が必要です。個々の回帰ケースは `regression-cases.tsv` に記録します。`check` と `snapshot` は Cargo のテストバイナリをビルドし、libtest の一覧（通常・ignore）と Python の unittest の一覧を取得します。旧版の文書テストを読み込むため、同じ Python 環境で `python3 -m pip install -r /path/to/rusk-c-0.1.1/requirements-docs.txt` を実行してください。`report` は保存済みの台帳だけで実行できます。AtCoder のマクロ生成テストは対応する解答のサンプル検証から集計し、それ以外の個別テストはケース単位で根拠を登録します。

旧版のソースやコマンドをそのまま使う場合は、`rusk --compat=0.1` で Rusk 0.1.1 に処理を渡せます。`RUSK_LEGACY` に 0.1.1 の実行ファイルを指定できます。省略時は ε の実行ファイルと同じディレクトリにある `rusk-0.1` を使います。この経路の `compile` は旧版の C++20 出力を使います。

```sh
RUSK_LEGACY=/path/to/rusk-0.1.1 target/release/rusk --compat=0.1 compile main.rusk -o main.cpp
```

### 旧版の共有を使うコードの移植

0.1 の `a := b` は、以後の更新が両方の名前から見えるようにします。ε の `a = b` はその時点の値をコピーします。旧ソースで何を共有していたかに応じて書き換えます。

| 旧版で共有を使う目的 | ε での書き方 |
|---|---|
| 関数で呼び出し元の変数を更新する | 定義を `fn update(ref x: Int) { x = 5; }` とし、呼び出し側は `update(x);` と書く。 |
| 関数が返す配列要素を通じて元の配列を更新する | 配列と添字を更新関数に渡す。たとえば `fn set_first(ref a: Vec<Int>, value: Int) { a[0] = value; }` と書ける。 |
| 複数の場所から同じ値を指し、実行中に共有先を変える | 値は配列に一つずつ格納し、利用する側は添字を持つ。共有先を変えるときは添字を代入し、中身を変えるときはその添字の要素を更新する。 |
| 後の更新から独立した値を保持する | `let saved = value;` と書く。配列の入れ子もコピーされる。 |

旧版の回帰プログラムと移植後のコードを対で収録しています。[関数・戻り値の移植例](tests/cases/ref_migration/)では配列の更新と置き換えを、[共有先を変更する移植例](tests/cases/rebind_slots/)では添字による共有を扱います。各例の `v0.1/main.rusk` を旧版で、`main.rusk` を ε で実行し、同じ入力について出力を照合します。

トップレベルの `include "relative/path.rusk";` は、そのファイルの位置に別の Rusk ファイルの内容を読み込みます。相対パスは記述したファイルの実体のディレクトリを基準に解決します。同じ実体は一度だけ読み込み、循環は経路付きで診断します。`rusk dependencies main.rusk` は入力ファイルと読み込んだファイルの絶対パスを一覧にします。`#interactive` は起点のファイルで指定します。

`assert(condition)` は `Bool` を1個受け取り、偽ならその位置で `assertion failed` と報告して終了します。

明示的にコピーする `copy(value)`、整数の `min`・`max`・`abs` と数論関数、配列の `sum`・整列・順列・最長増加部分列、接尾辞配列の `suffix_array`・`lcp_array`、文字列の `z_algorithm`・`longest_common_subsequence`、格子の `grid_shortest_path` はコンパイラーに同梱され、直接呼び出せます。明示的に同梱版と同じソースを `include` した場合はその実ファイルを使います。生成コードには呼び出した標準関数とその依存先が入ります。自作関数と標準関数は同じ名前でオーバーロードできます。引数型と優先順位が同じ候補が残る呼び出しはコンパイルエラーになります。

`values.sum()` は要素型の初期値から順に加算し、`values.sum(seed)` は指定した値から加算します。整数の途中和が範囲を超えると実行時エラーです。文字列と配列の加算では左から連結します。ε は空配列を初期値にできるため、`[[1, 2], [3]].sum()` の結果は `[1, 2, 3]` です。

`lib/math/number-theory.rusk` は `Int` の `gcd`、`lcm`、`ceil_div`、`isqrt`、`is_prime` を提供します。`gcd` と `lcm` の結果は非負で、`Int` の範囲外ならエラーになります。`isqrt` は非負の整数の平方根を切り捨てます。

`pow_mod(a, n, m)` は非負の指数と正の法に対して `a` の `n` 乗の非負剰余を返します。中間の積が `Int` に収まらない場合も計算できます。

`longest_common_subsequence(x, y)` は2つの文字列の最長共通部分列の長さを返します。`grid_shortest_path(grid, h, w)` は長さ `w` の文字列 `h` 行を受け取り、上下左右に移動して左上から右下までにかかる最少歩数を返します。`#` は壁で、到達不能なら `-1` です。行数と列数は正で、全行が指定した幅であることを検査します。

標準の `Graph(n)` は頂点番号が 0 から始まるグラフを作ります。`g.add_edge(u, v)` は重み 1 の無向辺を、`g.add_directed_edge(u, v, w)` は重み付き有向辺を追加します。`g.neighbors(u)` と `g.edges()` は追加順のコピーを返します。グラフを変数に束縛すると、`topological_sort(g)` は閉路があれば `None`、`strongly_connected_components(g)` は縮約グラフのトポロジカル順で成分を返します。

`in g(n, m): Graph;` は 1 始まりの無向辺を m 本読みます。0 始まりの重み付き有向辺は `in g(n, m, directed: true, padding: 0, weighted: true): Graph;` と書けます。末尾の位置引数は順に頂点番号に加える値、重みの有無、有向辺かどうかです。`rd g(...);` でグラフ全体を読み直せます。

`Tree(g)` は無向グラフのコピーを作り、頂点が1個以上で辺が木を成すことを検査します。`in roads(n): Tree;` は1始まりの辺を n−1 本読みます。0始まりの重み付き入力は `in roads(n, 0, true): Tree;` です。`let t = RootedTree(roads, root);` と書くと、`t.parent(v)` は根で `None`、`t.depth(v)` は根からの辺数を返します。`t.children(v)`、`t.preorder()`、`t.postorder()` は入力辺の順序に従う独立した配列を返します。

`bfs(g, s)` は辺数、`zero_one_bfs(g, s)` は重みが 0・1 の辺、`shortest_path_dijkstra(g, s)` は非負の重みを使って最短経路を求めます。無向グラフの `minimum_spanning_forest(g)` は最小全域森の合計重みと、採用した辺の入力順の添字列を返します。重みが等しい場合は添字の小さい辺を優先します。最短経路の結果の `.distance(v)` は `Option<Int128>`、`.path(v)` は始点からの頂点列を格納した `Option<Vec<Int>>` です。到達できない頂点ではどちらも `None` になります。

`let table = Lca(tree, root);` で倍増表を作ると、`table.lca(u, v)`、`table.ancestor(v, steps)`、`table.distance(u, v)` を O(log n) で求められます。距離は負の辺も含めて `Int128` で計算します。`tree_diameter_path(tree)` は非負の辺の重みで測った直径と頂点列を返します。辺数で測るには `tree_diameter_path(tree, weighted: false)` と書けます。

標準の `let sieve = PrimeSieve(limit);` は上限を含む最小素因数表を `IntArray` に格納します。`sieve.is_prime(n)` は定数時間で判定し、`sieve.factorize(72)` は `[(2, 3), (3, 2)]`、`sieve.divisors(12)` は `[1, 2, 3, 4, 6, 12]` を返します。3つの問い合わせは篩を `ref` で受け取るため、先に変数に束縛します。

`lib/math/prime-sieve.rusk` の `smallest_prime_factors(limit)` は、上限を含む最小素因数の表を `Vec<Int>` で返します。表を作った後は `sieve_is_prime(table, n)` で定数時間の素数判定ができます。`prime_factorization(table, n)` は素数と指数を交互に並べます。たとえば 72 の結果は `[2, 3, 3, 2]` です。`divisors(table, n)` は正の約数を昇順に返します。

`z_algorithm(text)` は各接尾辞と文字列全体の共通接頭辞長を返します。

`popcount(x)` は Int の64ビット表現で立っているビット数、`trailing_zeros(x)` は下位から連続するゼロの数を返します。`trailing_zeros(0)` の結果は64です。

`lib/algorithms/scalar.rusk` は整数の `min(a, b)`、`max(a, b)`、`abs(x)` を提供します。`abs` に `Int` の最小値を渡すとオーバーフローの実行時エラーになります。

`lib/algorithms/int-order.rusk` は `Int`・`Char`・`Bool`・`Str` と、それらの入れ子配列を要素に持つ配列を扱います。`a.sort()` と `a.reverse()` は元の配列を更新し、`a.sorted()` は昇順のコピーを返します。`a.unique()` は隣り合う同値要素を一つにまとめて新しい長さを返します。昇順の配列変数に対する `a.bisect_left(x)` と `a.bisect_right(x)` は、それぞれ初めて `x` 以上、または `x` より大きくなる添字を返します。該当要素がなければどちらも配列長を返します。`inversion_number(a)` は元の配列を保持し、転倒数を `Int128` で返します。

配列変数の `a.rotate(k)` は位置 `k` を先頭に移します。`a.nth_element(k)` は昇順で位置 `k` に来る要素を確定し、その前後を分割します。`a.partial_sort(k)` は小さい方から `k` 個を先頭に昇順で並べます。いずれも `0 <= k <= a.len()` が必要です。`nth_element` は `k == a.len()` で元の配列を保ちます。

昇順の2配列は `merge_sorted` で併合できます。`set_union`、`set_intersection`、`set_difference`、`set_symmetric_difference` は重複の個数を考慮します。各値の左右の個数が3個と2個なら、結果に残る個数はそれぞれ3、2、1、1個です。結果の要素はコピーされます。

`partial_sum(a)` は各位置までの累積和、`adjacent_difference(a)` は先頭の値と各隣接差を返します。`inner_product(a, b, seed)` は同じ長さの配列の対応する要素を掛け、初期値に左から順に加えます。

`lib/algorithms/permutation.rusk` の `argsort(a)` は、値の昇順に並べた元の添字を返します。同じ値の添字は元の順序を保ちます。`inverse_permutation(p)` は 0 始まりの逆置換を返します。`a.reverse_range(left, right)` は半開区間を反転します。`a.next_permutation()` と `a.prev_permutation()` は配列を辞書順で次・前の順列に更新します。端に達するともう一方の端に戻して `false` を返します。

`for row in permutations([2, 1, 1]) { wt row; }` は `1 1 2`、`1 2 1`、`2 1 1` を順に出力します。各回に独立した配列を返し、途中で `break` できます。空配列にも順列が 1 個あります。

独自型を `for` で走査するには、走査元を受け取ってカーソルを返す `__iter__`、カーソルを受け取って `Bool` を返す `__iter_has_next__`、次の要素を返す `__iter_next__` を定義します。ループは最初に `__iter__` を 1 回呼び、返されたカーソルを保持します。位置を進める仮引数には `ref` を付けます。`for row in it` は順列カーソルのコピーを走査し、`__iter_next__(it)` は指定したカーソルを進めます。

`lib/dp/longest-increasing-subsequence.rusk` は、比較できる要素の配列に対して `longest_increasing_subsequence(values, strict)` で全体の最長長、`longest_increasing_subsequence_lengths(values, strict)` で各位置を末尾とする最長長、`longest_increasing_subsequence_restore(values, strict)` で最長部分列の添字を返します。引数を省くか `strict: true` を渡すと狭義単調増加、`strict: false` を渡すと非減少です。

`lib/graph/tree-queries.rusk` は整数配列の隣接リストで、根付き木の探索、最小共通祖先、祖先や経路上の頂点への移動を提供します。経路の範囲を外れる移動は `-1` を返します。`lib/graph/dijkstra.rusk` の `dijkstra_int` は、同じ隣接リストで非負の辺重みを扱い、距離と直前の頂点を参照引数に書き込みます。到達不能な頂点は `-1` です。距離の加算が `Int` の範囲を超えると実行時エラーになります。

`lib/collections/int-dictionary.rusk` は整数キーと整数値の辞書です。空の配列 `nodes` と根の変数 `root = -1` を用意し、`int_dict_set(nodes, root, key, value)` で登録・更新、`int_dict_get_or(nodes, root, key, fallback)` で取得します。

[Library Checker の解答](verification/library_checker/) は ε の実行ファイルを公式チェッカーで検証します。引数で解答を指定しない場合は、旧版の台帳にある全 18 解答が揃っていることも検査します。CI と同じジェネレーターのリビジョンは `5994acc0f088a2fe84e8cc854a671053a9bfbaf6` です。生成済みの入力・正解・チェッカーを含むチェックアウトを `--problems` に渡します。

```sh
cargo build --release --locked
python3 tests/library_checker.py --list-problems
python3 tests/library_checker.py --problems /path/to/generated-library-checker-problems
python3 tests/library_checker.py --problems /path/to/generated-library-checker-problems --backend cpp
```

[AOJ の解答](verification/aoj/) と [AtCoder の解答](examples/atcoder/) の移植状況は互換性台帳で追跡しています。検証対象は旧版の AOJ 53解答・AtCoder 128解答です。[原文からの変更点](docs/migration-0.2.md#ジャッジ用解答の移植)も記録しています。AOJ のサンプルはローカルの `~/procon-statements/aoj/problems` にある JSON を使います。AtCoder は旧版の固定リビジョンからサンプルを読みます。`--allow-missing` を付けると移植途中の一覧を検証でき、台帳に検証結果を記録済みの解答は必須です。

```sh
python3 tests/judge_samples.py aoj --allow-missing
python3 tests/judge_samples.py atcoder --reference /path/to/rusk-c-0.1.1 --allow-missing
```
