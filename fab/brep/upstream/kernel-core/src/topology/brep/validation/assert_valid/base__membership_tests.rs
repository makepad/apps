
    use super::*;

    /// Every (owner, member) pair of `b`'s lists, read off the lists one by one.
    fn pairs(b: &Brep) -> BTreeSet<(Owner, EntityRef)> {
        use EntityRef as E;
        let brep = Owner::Entity(E::Brep(BrepId::from_index(0)));
        let mut out = BTreeSet::new();
        out.extend(b.region_links().into_iter().map(|r| (brep, E::Region(r))));
        out.extend(b.face_list().iter().map(|&f| (Owner::FaceList, E::Face(f))));
        out.extend(b.edge_list().iter().map(|&e| (Owner::EdgeList, E::Edge(e))));
        out.extend(
            b.vertex_list()
                .iter()
                .map(|&v| (Owner::VertexList, E::Vertex(v))),
        );
        for (r, region) in b.regions().iter() {
            let owner = Owner::Entity(E::Region(r));
            out.extend(region.shells.iter().map(|&s| (owner, E::Shell(s))));
        }
        for (s, shell) in b.shells().iter() {
            if let ShellMembers::Faceuses(fus) = &shell.members {
                let owner = Owner::Entity(E::Shell(s));
                out.extend(fus.iter().map(|&fu| (owner, E::Faceuse(fu))));
            }
        }
        for (fu, faceuse) in b.faceuses().iter() {
            let owner = Owner::Entity(E::Faceuse(fu));
            out.extend(faceuse.loopuses.iter().map(|&lu| (owner, E::Loopuse(lu))));
        }
        for (f, face) in b.faces().iter() {
            let owner = Owner::Entity(E::Face(f));
            out.extend(face.loops.iter().map(|&l| (owner, E::Loop(l))));
        }
        for (e, edge) in b.edges().iter() {
            let owner = Owner::Entity(E::Edge(e));
            out.extend(edge.edgeuses.iter().map(|&eu| (owner, E::Edgeuse(eu))));
        }
        for (v, vertex) in b.vertices().iter() {
            let owner = Owner::Entity(E::Vertex(v));
            out.extend(
                vertex
                    .vertexuses
                    .iter()
                    .map(|&vu| (owner, E::Vertexuse(vu))),
            );
        }
        out
    }

    #[test]
    fn one_edge_at_a_busy_vertex_uses_indexed_membership() {
        let mut k = crate::kernel::Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let e = b.edge_list()[0];
        let v = crate::topology::edge::vertices(&b, e, None)
            .unwrap()
            .into_iter()
            .flatten()
            .next()
            .unwrap();
        assert!(matches!(
            Index::for_local(&b, &[], &[e], &[v]),
            Index::Direct
        ));
        // Only exercise the selection rule. No geometric traversal is
        // needed to model the length of the apex's use list.
        let uses = &mut b.vertex_mut(v).unwrap().vertexuses;
        uses.resize(1024, uses[0]);
        assert!(matches!(
            Index::for_local(&b, &[], &[e], &[v]),
            Index::Full(_)
        ));
    }

    #[test]
    fn direct_lookup_matches_the_full_index_for_members_and_nonmembers() {
        let mut kernel = crate::kernel::Kernel::default();
        let body = crate::primitive::api_primitives::create_box(
            &mut kernel,
            crate::math::Point3::ZERO,
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let full = Index::new(&body);
        assert!(matches!(full, Index::Full(_)), "expected a full index");
        let entries = pairs(&body);
        assert!(!entries.is_empty());
        for &(owner, _) in &entries {
            for &(_, member) in &entries {
                assert_eq!(
                    Index::Direct.contains(&body, owner, member),
                    full.contains(&body, owner, member),
                    "{owner:?} {member:?}"
                );
                assert_eq!(
                    full.contains(&body, owner, member),
                    entries.contains(&(owner, member)),
                    "{owner:?} {member:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
