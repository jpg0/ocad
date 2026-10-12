# Engine talks to Kernel over a stateless, hash-addressed subprocess protocol

The Engine sends a whole immutable Geometry tree to a long-lived Rust helper process and receives a Mesh; no Kernel object handles cross the boundary. The Kernel may cache by subtree content hash, but the cache is disposable, so a crash or restart cannot cause state drift. Rejected: in-process FFI, because GC-finalised handles add lifetime bugs and a Rust panic would take down the Engine and unsaved editor state.
