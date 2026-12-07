use std::fmt::Write;

// The fields of a tuple can have unrelated types. Generate ordinary generic
// Rusk declarations for the arities in the program and use normal overload
// resolution for each field, including nested tuples and user-defined hooks.
pub(super) fn declarations(arity: usize) -> String {
    let params = (0..arity)
        .map(|i| format!("T{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let pair = format!("a: ({params}), b: ({params})");
    let mut code = String::new();
    writeln!(code, "fn __eq__<{params}>({pair}) -> Bool {{").unwrap();
    for i in 0..arity {
        writeln!(code, "if !(a[{i}] == b[{i}]) {{ return false; }}").unwrap();
    }
    code.push_str("return true; }\n");
    writeln!(code, "fn __lt__<{params}>({pair}) -> Bool {{").unwrap();
    for i in 0..arity {
        writeln!(code, "let x{i} = a[{i}]; let y{i} = b[{i}];").unwrap();
        writeln!(
            code,
            "if x{i} < y{i} {{ return true; }} if y{i} < x{i} {{ return false; }}"
        )
        .unwrap();
    }
    code.push_str("return false; }\n");
    for (name, body) in [
        ("__ne__", "!(a == b)"),
        ("__le__", "!(b < a)"),
        ("__gt__", "b < a"),
        ("__ge__", "!(a < b)"),
    ] {
        writeln!(
            code,
            "fn {name}<{params}>({pair}) -> Bool {{ return {body}; }}"
        )
        .unwrap();
    }
    writeln!(code, "fn __cmp__<{params}>({pair}) -> Ordering {{").unwrap();
    for i in 0..arity {
        writeln!(code, "let x{i} = a[{i}]; let y{i} = b[{i}];").unwrap();
        writeln!(
            code,
            "let order{i} = x{i} <=> y{i}; if !is_equal(order{i}) {{ return order{i}; }}"
        )
        .unwrap();
    }
    code.push_str("return Ordering::Equal; }\n");
    writeln!(code, "fn __hash__<{params}>(a: ({params})) -> Int {{").unwrap();
    // Include the field order and hash each value through its own overload.
    code.push_str("let state = 0;\n");
    for i in 0..arity {
        writeln!(code, "let x{i} = a[{i}];").unwrap();
        writeln!(
            code,
            "state = ((state << 9) | ((state >> 55) & 511)) ^ __hash__(x{i});"
        )
        .unwrap();
    }
    code.push_str("return state; }\n");
    let fields = (0..arity)
        .map(|i| format!("a[{i}]"))
        .collect::<Vec<_>>()
        .join(",");
    writeln!(
        code,
        "fn __write__<{params}>(a: ({params})) {{ wr {fields}; }}"
    )
    .unwrap();
    code
}
