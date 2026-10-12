# vcad is consumed as a pinned submodule behind our own Rust helper crate

vcad is young and third-party (and needs sibling `tang`/`phyz` checkouts), so we pin a commit and wrap it in a thin helper crate that speaks our protocol. Operations vcad lacks (e.g. 2D offset, hull, minkowski, 3MF export) are deferred from v1 rather than reimplemented; fork only if a deferred gap becomes necessary.
