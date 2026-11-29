# Attribution

Fab's tessellator ports two functions from solidcore at commit
`88c4e8eb9e548034e1af2a76f120a5727f2ef5ee`, under the Apache License, Version 2.0.
See the [licence](../upstream/kernel/LICENSE) and [NOTICE](NOTICE).

- `crates/solidcore-tess/src/mesher/mod.rs::split_thin_loops`
- `crates/solidcore-tess/src/mesher/edges.rs::split_segments`

Fab splits only edge parameters before triangulation. It omits the upstream node cap and
reports an unsplittable loop as a tessellation error naming its face.
