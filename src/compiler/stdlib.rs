mod tuples;
use crate::{
    source::SourceFiles,
    syntax::{self, ast},
};
use std::collections::HashSet;

pub(super) struct Module {
    pub(super) path: &'static str,
    source: &'static str,
    private: &'static [&'static str],
    opaque: &'static [&'static str],
    immutable: &'static [&'static str],
    intrinsics: &'static [&'static str],
}

macro_rules! module {
    ($path:literal $(, $helper:literal)*) => {
        Module {
            path: concat!("<stdlib/", $path, ">"),
            source: include_str!(concat!("../../lib/", $path)),
            private: &[$($helper),*],
            intrinsics: &[],
            opaque: &[],
            immutable: &[],
        }
    };
}

const MODULES: &[Module] = &[
    module!("core/objects.rusk"),
    Module {
        intrinsics: &["__bool__", "__not__"],
        ..module!("core/logic.rusk")
    },
    module!("core/int128.rusk"),
    module!(
        "core/float.rusk",
        "float_parse",
        "float_trunc",
        "float_order_key",
        "float_at_least_power",
        "float_from_decimal",
        "float_zeros",
        "float_prefix",
        "float_sign",
        "float_special",
        "float_interval",
        "float_round_up",
        "float_fixed_digits",
        "float_boundary",
        "float_within"
    ),
    Module {
        opaque: &["BigInt"],
        ..module!(
            "math/big-int.rusk",
            "big_trim",
            "big_scale_add",
            "big_compare",
            "big_add",
            "big_subtract",
            "big_divmod",
            "big_to_wide",
            "big_twos",
            "big_bitwise",
            "big_shift"
        )
    },
    Module {
        intrinsics: &["__coalesce_test__", "__coalesce_value__", "__unwrap__"],
        ..module!("collections/option.rusk")
    },
    module!("collections/vec-comparison.rusk"),
    Module {
        opaque: &["Dict", "Set", "HashIter", "HashEntry"],
        ..module!(
            "collections/hash.rusk",
            "hash_combine",
            "hash_bucket",
            "hash_find",
            "hash_grow",
            "hash_put",
            "hash_relink",
            "hash_erase"
        )
    },
    module!("core/ordering.rusk", "ordering_rank", "compare_values"),
    Module {
        immutable: &["PersistentSegTreeNode"],
        ..module!(
            "data_structures/persistent-segtree.rusk",
            "__persistent_segtree_build__",
            "__persistent_segtree_update__",
            "__persistent_segtree_prod__",
            "__persistent_segtree_branch__"
        )
    },
    module!("core/metadata.rusk"),
    Module {
        opaque: &[
            "Range",
            "RangeIter",
            "ReverseRangeIter",
            "SteppedRange",
            "SteppedRangeIter",
        ],
        ..module!("iter/range.rusk")
    },
    Module {
        opaque: &["Iter", "ValueArrayIter", "ReverseVecIter", "ReverseStrIter"],
        ..module!("iter/sequences.rusk", "__next_index__", "__prev_index__")
    },
    Module {
        opaque: &["Enumerated", "Zipped", "Filtered", "Mapped"],
        ..module!("iter/adapters.rusk")
    },
    module!("collections/value-array.rusk"),
    Module {
        opaque: &["ReadonlySlice"],
        ..module!(
            "collections/slice.rusk",
            "make_slice",
            "slice_index",
            "slice_store"
        )
    },
    Module {
        opaque: &["BitVec", "Bits", "BitVecIter", "BitsIter"],
        ..module!(
            "data_structures/bit-vector.rusk",
            "bit_trim",
            "bit_index",
            "bit_combine",
            "bit_unsigned_right",
            "bit_shift"
        )
    },
    Module {
        opaque: &["Array", "ArrayIter"],
        ..module!("data_structures/array.rusk")
    },
    module!("collections/potential-union-find.rusk"),
    module!(
        "data_structures/potentialized-unionfind.rusk",
        "__potential_find__"
    ),
    module!("data_structures/unionfind.rusk"),
    Module {
        opaque: &["Compress"],
        ..module!("data_structures/compress.rusk", "compress_boundary")
    },
    Module {
        opaque: &["Deque", "DequeIter"],
        ..module!("data_structures/deque.rusk", "deque_index", "deque_grow")
    },
    Module {
        opaque: &["OrderedDict", "OrderedDictNode", "OrderedDictIter"],
        ..module!(
            "data_structures/ordered-dict.rusk",
            "ordered_height",
            "ordered_refresh",
            "ordered_rotate_left",
            "ordered_rotate_right",
            "ordered_balance",
            "ordered_put",
            "ordered_remove",
            "ordered_extreme",
            "ordered_find",
            "ordered_bound"
        )
    },
    Module {
        opaque: &["OrderedSet", "OrderedSetIter"],
        ..module!("data_structures/ordered-set.rusk")
    },
    Module {
        opaque: &["MultiSet", "MultiSetIter", "MultiSetBucket", "MultiSetSlot"],
        ..module!(
            "data_structures/multiset.rusk",
            "multiset_release",
            "multiset_bound_value"
        )
    },
    module!("data_structures/mex-update.rusk"),
    module!("data_structures/counter.rusk"),
    module!("data_structures/fenwick-tree.rusk"),
    module!(
        "data_structures/prefix-sum-2d.rusk",
        "__accumulate_grid__",
        "__check_rectangle__"
    ),
    module!("data_structures/sum-segtree.rusk"),
    module!("data_structures/segtree.rusk"),
    module!(
        "data_structures/int-lazy-segtree.rusk",
        "__value_lazy_segtree_apply_node__",
        "__value_lazy_segtree_push__",
        "__value_lazy_segtree_apply_range__",
        "__value_lazy_apply_range_reference__",
        "__value_lazy_segtree_prod__",
        "__value_lazy_prod_reference__",
        "__value_lazy_segtree_set__",
        "__value_lazy_set_reference__"
    ),
    module!(
        "data_structures/int-segtree.rusk",
        "__build_value_segtree__",
        "__value_segtree_set__",
        "__value_segtree_get__",
        "__value_segtree_prod__",
        "__value_segtree_max_right__",
        "__value_segtree_min_left__"
    ),
    module!(
        "data_structures/lazy-segtree.rusk",
        "__lazy_segtree_apply_node__",
        "__lazy_segtree_push__",
        "__lazy_segtree_apply_range__",
        "__lazy_segtree_prod__",
        "__lazy_segtree_set__"
    ),
    module!("data_structures/rollback-unionfind.rusk"),
    module!(
        "algorithms/aggregate.rusk",
        "sum_values",
        "extreme_index",
        "selected_item"
    ),
    module!(
        "data_structures/priority-queue.rusk",
        "__priority_queue_sift_down__"
    ),
    module!("algorithms/sequence.rusk"),
    module!("algorithms/search.rusk"),
    module!("algorithms/find.rusk"),
    module!("algorithms/scalar.rusk"),
    module!(
        "algorithms/selection.rusk",
        "selection_swap",
        "selection_sift",
        "selection_heap",
        "selection_set"
    ),
    module!("math/numeric.rusk"),
    Module {
        opaque: &["ModInt"],
        ..module!(
            "math/modular-arithmetic.rusk",
            "modular_add",
            "modular_multiply"
        )
    },
    module!("math/combinatorics.rusk"),
    module!(
        "graph/graph.rusk",
        "graph_add_edge",
        "graph_edge_at",
        "graph_endpoints"
    ),
    module!(
        "graph/general-graph.rusk",
        "graph_check_vertex",
        "graph_adjacency"
    ),
    module!(
        "graph/shortest-path.rusk",
        "__graph_distance_before__",
        "__dijkstra_rows__"
    ),
    module!(
        "graph/lca.rusk",
        "__tree_lift__",
        "__tree_walk__",
        "__tree_diameter__"
    ),
    module!("graph/tree.rusk"),
    module!("graph/rooted-tree.rusk"),
    module!("graph/rerooting-dp.rusk", "__rerooting_dp__"),
    module!("graph/grid-graph.rusk", "grid_visit"),
    module!("dp/longest-common-subsequence.rusk"),
    module!("algorithms/int-order.rusk", "int_merge_sort", "int_bisect"),
    module!(
        "algorithms/permutation.rusk",
        "permutation_before",
        "permutation_sift",
        "advance_permutation"
    ),
    module!("math/number-theory.rusk", "__extended_gcd__"),
    module!("math/prime-sieve.rusk"),
    module!("dp/longest-increasing-subsequence.rusk", "lis_tails"),
    module!("string/z-algorithm.rusk"),
    module!(
        "string/suffix-array.rusk",
        "suffix_tail_rank",
        "suffix_order",
        "suffix_lcp"
    ),
];

// An explicit copy of a bundled module keeps its real path for diagnostics
// and dependencies, including when the project or the binary is relocated.
pub(super) fn bundled_module(source: &str) -> Option<&'static Module> {
    MODULES.iter().find(|module| module.source == source)
}

impl Module {
    pub(super) fn declare(
        &self,
        item: ast::Item,
        program: &mut ast::Program,
    ) -> Result<(), String> {
        match item {
            ast::Item::Statement(ast::Statement::TypeDeclaration(mut ty)) => {
                use crate::types::RecordAccess;
                let name = ty.name.text.as_str();
                ty.access = if self.immutable.contains(&name) {
                    RecordAccess::Immutable
                } else if self.opaque.contains(&name) {
                    RecordAccess::Private
                } else {
                    RecordAccess::Public
                };
                program.library_types.push(ty)
            }
            ast::Item::Function(mut function) => {
                function.origin = if self.intrinsics.contains(&function.name.text.as_str()) {
                    ast::FunctionOrigin::Intrinsic
                } else if self.private.contains(&function.name.text.as_str()) {
                    ast::FunctionOrigin::LibraryPrivate
                } else {
                    ast::FunctionOrigin::Library
                };
                program.functions.push(function);
            }
            _ => {
                return Err(format!(
                    "{}: expected a standard function or type declaration",
                    self.path
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn append(
    program: &mut ast::Program,
    sources: &mut SourceFiles,
    explicit: &HashSet<&'static str>,
    mut tuple_arities: std::collections::BTreeSet<usize>,
) -> Result<(), String> {
    for module in MODULES {
        if explicit.contains(module.path) {
            continue;
        }
        let file = sources.add(module.path.into(), None);
        let cst = syntax::parse_cst(module.source, sources.path(file))?;
        let unit = ast::lower(&cst, file, sources)?;
        tuple_arities.extend(unit.tuple_arities);
        for item in unit.items {
            module.declare(item, program)?;
        }
    }
    for arity in tuple_arities {
        let file = sources.add(format!("<stdlib/derive/tuple-{arity}.rusk>").into(), None);
        let source = tuples::declarations(arity);
        let cst = syntax::parse_cst(&source, sources.path(file))?;
        for item in ast::lower(&cst, file, sources)?.items {
            let ast::Item::Function(mut function) = item else {
                unreachable!()
            };
            function.origin = ast::FunctionOrigin::Derived;
            program.functions.push(function);
        }
    }
    Ok(())
}
