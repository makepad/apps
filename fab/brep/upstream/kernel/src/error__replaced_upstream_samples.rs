
    use super::SolidError;

    /// The typed failures of five areas that replaced an `Upstream` with `code` (#13790):
    /// an intersection's, a geometry utility's, a topology routine's, an offset routine's and
    /// a blend routine's, at `entity` when one is given.
    pub(crate) fn replaced_upstream(
        operation: &'static str,
        code: i32,
        entity: Option<crate::error::EntityRef>,
    ) -> [SolidError; 5] {
        use crate::error::{
            blend::BlendFailure, geom::GeomFailure, intersect::IntersectFailure,
            offset::OffsetFailure, topology::TopologyFailure, Failure, Reason,
        };
        let typed = |reason: Reason| {
            let f = Failure::new(operation, reason).with_status(code);
            match entity {
                Some(e) => f.at(e),
                None => f,
            }
            .into_error()
        };
        [
            typed(Reason::Intersect(IntersectFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Geom(GeomFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Topology(TopologyFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Offset(OffsetFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Blend(BlendFailure::Failed(
                "replaced an upstream status",
            ))),
        ]
    }

    /// Typed failures with `code` that never stood for an upstream status (#13790): a sweep's
    /// station cap and a curve length's floor.
    pub(crate) fn native_failures(operation: &'static str, code: i32) -> [SolidError; 2] {
        use crate::error::{curve::CurveFailure, sweep::SweepFailure, Failure, Reason};
        let typed = |reason: Reason| {
            Failure::new(operation, reason)
                .with_status(code)
                .into_error()
        };
        let natives = [
            typed(Reason::Sweep(SweepFailure::RailPastStationCap {
                asked: 1e-6,
                reached: 1e-3,
                wires: 64,
            })),
            typed(Reason::Curve(CurveFailure::LengthBelowFloor {
                asked: 1e-12,
                floor: 1e-9,
                pieces: 8,
            })),
        ];
        for e in &natives {
            assert_eq!(e.upstream_status(), None, "{e:?}");
        }
        natives
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
