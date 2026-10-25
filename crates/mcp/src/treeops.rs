use kernel_host::geometry::{Op, Tree};

fn next_id(nodes: &std::collections::BTreeMap<u64, Op>) -> u64 {
    nodes.keys().next_back().copied().unwrap_or(0) + 1
}

/// A minus B, as one Geometry tree: B is copied past A's node ids, and every
/// node reference inside B is shifted with it.
pub fn difference(a: &Tree, b: &Tree) -> Tree {
    let shift = next_id(&a.nodes);
    let mut nodes = a.nodes.clone();
    for (id, op) in &b.nodes {
        nodes.insert(id + shift, shifted(op, shift));
    }
    let root = next_id(&nodes);
    nodes.insert(
        root,
        Op::Difference {
            left: a.root,
            right: b.root + shift,
        },
    );
    Tree { nodes, root }
}

/// Remove a horizontal band, the equivalent of `geomdiff --ignore-z`.
pub fn mask_band(tree: &Tree, lo: f64, hi: f64) -> Tree {
    let mut nodes = tree.nodes.clone();
    let cube = next_id(&nodes);
    nodes.insert(
        cube,
        Op::Cube {
            size: [20_000.0, 20_000.0, (hi - lo).max(1e-6)],
        },
    );
    let moved = cube + 1;
    nodes.insert(
        moved,
        Op::Translate {
            child: cube,
            offset: [-10_000.0, -10_000.0, lo],
        },
    );
    let root = moved + 1;
    nodes.insert(
        root,
        Op::Difference {
            left: tree.root,
            right: moved,
        },
    );
    Tree { nodes, root }
}

fn shifted(op: &Op, shift: u64) -> Op {
    let child = |id: &u64| id + shift;
    match op {
        Op::Union { left, right } => Op::Union {
            left: child(left),
            right: child(right),
        },
        Op::Difference { left, right } => Op::Difference {
            left: child(left),
            right: child(right),
        },
        Op::Intersection { left, right } => Op::Intersection {
            left: child(left),
            right: child(right),
        },
        Op::Translate {
            child: node,
            offset,
        } => Op::Translate {
            child: child(node),
            offset: *offset,
        },
        Op::Rotate {
            child: node,
            angles,
        } => Op::Rotate {
            child: child(node),
            angles: *angles,
        },
        Op::Scale {
            child: node,
            factor,
        } => Op::Scale {
            child: child(node),
            factor: *factor,
        },
        Op::Mirror {
            child: node,
            plane_origin,
            plane_normal,
        } => Op::Mirror {
            child: child(node),
            plane_origin: *plane_origin,
            plane_normal: *plane_normal,
        },
        Op::LinearExtrude {
            child: node,
            height,
            center,
            twist,
            scale,
            slices,
        } => Op::LinearExtrude {
            child: child(node),
            height: *height,
            center: *center,
            twist: *twist,
            scale: *scale,
            slices: *slices,
        },
        Op::RotateExtrude {
            child: node,
            angle,
            segments,
        } => Op::RotateExtrude {
            child: child(node),
            angle: *angle,
            segments: *segments,
        },
        Op::Offset {
            child: node,
            delta,
            segments,
            join,
        } => Op::Offset {
            child: child(node),
            delta: *delta,
            segments: *segments,
            join: *join,
        },
        Op::Resize {
            child: node,
            size,
            auto,
        } => Op::Resize {
            child: child(node),
            size: *size,
            auto: *auto,
        },
        Op::Projection { child: node, cut } => Op::Projection {
            child: child(node),
            cut: *cut,
        },
        Op::Hull { child: node } => Op::Hull { child: child(node) },
        Op::EdgeBlend {
            child: node,
            treatments,
            trimcorners,
        } => Op::EdgeBlend {
            child: child(node),
            treatments: treatments.clone(),
            trimcorners: *trimcorners,
        },
        Op::Affine {
            child: node,
            matrix,
        } => Op::Affine {
            child: child(node),
            matrix: *matrix,
        },
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn tree(nodes: Vec<(u64, Op)>, root: u64) -> Tree {
        Tree {
            nodes: nodes.into_iter().collect::<BTreeMap<_, _>>(),
            root,
        }
    }

    #[test]
    fn shifting_b_remaps_its_children() {
        let a = tree(
            vec![
                (1, Op::Cube { size: [1.0; 3] }),
                (
                    2,
                    Op::Translate {
                        child: 1,
                        offset: [1.0, 0.0, 0.0],
                    },
                ),
            ],
            2,
        );
        let b = tree(
            vec![
                (1, Op::Cube { size: [2.0; 3] }),
                (
                    2,
                    Op::Translate {
                        child: 1,
                        offset: [2.0, 0.0, 0.0],
                    },
                ),
            ],
            2,
        );
        let diff = difference(&a, &b);
        assert_eq!(diff.nodes[&4], Op::Cube { size: [2.0; 3] });
        assert_eq!(
            diff.nodes[&5],
            Op::Translate {
                child: 4,
                offset: [2.0, 0.0, 0.0]
            }
        );
        assert_eq!(diff.nodes[&6], Op::Difference { left: 2, right: 5 });
    }
}
