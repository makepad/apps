    use super::*;

    #[test]
    fn pane_links_sync_cameras_and_preserve_free_cameras() {
        let mut state = AppState::default();
        let second = state.view.add_pane(PaneLink::Free);
        state.park_pane(second);
        let linked = |how, to| PaneLink::Linked { how, to };
        for source in [PaneId::PRIMARY, second] {
            let view = &mut state.view;
            let synced = view.add_pane(linked(LinkHow::Synced, source));
            let flipped = view.add_pane(linked(LinkHow::Flipped, synced));
            let free = if source == second { PaneId::PRIMARY } else { view.add_pane(PaneLink::Free) };
            assert_eq!(view.pane(flipped).link, linked(LinkHow::Flipped, source), "creation resolves a linked Plate");
            let camera = Camera {
                eye: vec3(1.0, -2.0, 3.0),
                target: vec3(0.25, 0.5, 0.75),
                up: vec3(0.0, 1.0, 0.0),
                ortho: true,
                ortho_height: 2.0,
                fov_y_deg: 55.0,
                near: 0.125,
                far: 200.0,
                hung: true,
            };
            let independent = Camera { eye: vec3(-4.0, 5.0, 6.0), ..Camera::default() };
            *view.camera_mut(source) = camera;
            *view.camera_mut(free) = independent;
            view.settle_cameras();
            assert_eq!(*view.camera(source), camera, "settling must preserve the source camera");
            assert_eq!(*view.camera(synced), camera, "Synced must copy every source camera field");
            assert_eq!(*view.camera(free), independent, "Free must keep its independent camera");

            let moved = Camera { eye: vec3(2.0, -3.0, 4.0), ..camera };
            *view.camera_mut(synced) = moved;
            view.write_back(synced);
            assert_eq!(*view.camera(source), moved, "Synced navigation must write back every camera field");
            view.write_back(free);
            assert_eq!(*view.camera(source), moved, "Free navigation must preserve the source camera");
            assert_eq!(*view.camera(free), independent, "Free write_back must preserve its camera");

            let follower = view.add_pane(linked(LinkHow::Through, free));
            let vacant = PaneId(view.panes.len() as u16);
            let set_link = |pane, to| ShellAction::SetPaneLink { pane, link: linked(LinkHow::Synced, to) };
            view.pane_mut(follower).role = PaneRole::Device;
            assert!(!state.apply_core(&set_link(flipped, vacant)), "a vacant slot cannot be a source");
            assert!(!state.apply_core(&set_link(flipped, follower)), "a Device view cannot be a source even when it follows a Plate");
            assert!(!state.apply_core(&set_link(flipped, flipped)), "a linked pane cannot follow itself");
            assert_eq!(state.view.pane(flipped).link, linked(LinkHow::Flipped, source));
            assert!(!state.apply_core(&set_link(source, synced)), "resolving a follower cannot create a cycle");
            assert_eq!(state.view.pane(source).link, PaneLink::Free);
            assert!(state.apply_core(&set_link(free, flipped)));
            assert_eq!(state.view.pane(free).link, linked(LinkHow::Synced, source), "relinking resolves to the root");
            assert_eq!(state.view.pane(follower).link, linked(LinkHow::Through, source), "followers keep their link mode at the new root");

            if source == second {
                state.view.settle_cameras();
                assert_eq!(*state.view.camera(free), moved, "pane zero can derive from a later, parked Plate");
                let shown = [synced, flipped, free, follower].map(|id| (id, *state.view.camera(id)));
                *state.view.camera_mut(source) = independent;
                state.release_pane(source);
                assert_eq!(state.view.add_pane(PaneLink::Free), source, "the released source slot is reusable");
                state.view.settle_cameras();
                for (id, camera) in shown {
                    assert_eq!(state.view.pane(id).link, PaneLink::Free, "release must detach every follower");
                    assert_eq!(*state.view.camera(id), camera, "release must preserve the camera on screen");
                }
            }
        }
    }

    #[test]
    fn reflected_pane_cameras_derive_idempotently_and_write_back() {
        fn check(view: &mut ViewportState, source: PaneId, ortho: bool) {
            let source_camera = Camera {
                eye: vec3(0.5, -0.75, 1.25),
                target: vec3(0.125, 0.25, 0.375),
                up: vec3(0.0, 0.6, 0.8),
                ortho,
                ortho_height: 2.0,
                fov_y_deg: 55.0,
                near: 0.125,
                far: 200.0,
                hung: true,
            };
            *view.camera_mut(source) = source_camera;
            let flipped = view.add_pane(PaneLink::Linked { how: LinkHow::Flipped, to: source });
            let through = view.add_pane(PaneLink::Linked { how: LinkHow::Through, to: source });
            let reflected = Camera {
                eye: vec3(0.5, -0.75, -1.25),
                target: vec3(0.125, 0.25, -0.375),
                up: vec3(0.0, 0.6, -0.8),
                ..source_camera
            };
            view.settle_cameras();
            assert_eq!(*view.camera(source), source_camera, "reflection must preserve the source, ortho={ortho}");
            for pane in [flipped, through] {
                let camera = view.camera(pane);
                assert_eq!(camera.eye, reflected.eye, "{pane:?} must negate eye z over the bed, ortho={ortho}");
                assert_eq!(camera.target, reflected.target, "{pane:?} must negate target z over the bed, ortho={ortho}");
                assert_eq!(camera.up, reflected.up, "{pane:?} must reflect up as a direction, ortho={ortho}");
                assert_eq!(camera.ortho, source_camera.ortho, "{pane:?} must preserve the projection flag, ortho={ortho}");
                assert_eq!(*camera, reflected, "{pane:?} must preserve every other camera field, ortho={ortho}");
            }
            view.settle_cameras();
            for pane in [flipped, through] {
                assert_eq!(*view.camera(pane), reflected, "{pane:?} derive must be idempotent, ortho={ortho}");
            }

            let moved = Camera {
                eye: vec3(2.0, -3.0, -4.0),
                target: vec3(0.25, 0.5, -0.75),
                up: vec3(0.6, 0.0, -0.8),
                ortho_height: 1.5,
                ..reflected
            };
            for pane in [flipped, through] {
                *view.camera_mut(source) = source_camera;
                *view.camera_mut(pane) = moved;
                view.write_back(pane);
                let written = Camera {
                    eye: vec3(2.0, -3.0, 4.0),
                    target: vec3(0.25, 0.5, 0.75),
                    up: vec3(0.6, 0.0, 0.8),
                    ..moved
                };
                assert_eq!(*view.camera(source), written, "{pane:?} navigation must reflect back to the source, ortho={ortho}");
                view.settle_cameras();
                assert_eq!(*view.camera(pane), moved, "{pane:?} derive must retain the written-back navigation, ortho={ortho}");
            }

            // x + z = 2: a tilted, translated plane with a non-unit normal.
            *view.camera_mut(source) = source_camera;
            view.mirror_plane = [2.0, 0.0, 2.0, -4.0];
            view.settle_cameras();
            let tilted = Camera {
                eye: vec3(0.75, -0.75, 1.5),
                target: vec3(1.625, 0.25, 1.875),
                up: vec3(-0.8, 0.6, 0.0),
                ..source_camera
            };
            for pane in [flipped, through] {
                assert_eq!(*view.camera(pane), tilted, "{pane:?} must use the full plane equation without translating up, ortho={ortho}");
                *view.camera_mut(source) = Camera::default();
                view.write_back(pane);
                assert_eq!(*view.camera(source), source_camera, "{pane:?} must write back through the tilted plane, ortho={ortho}");
            }
        }

        for ortho in [false, true] {
            check(&mut ViewportState::default(), PaneId::PRIMARY, ortho);
            let mut view = ViewportState::default();
            let second = view.add_pane(PaneLink::Free);
            check(&mut view, second, ortho);
        }
    }

    #[test]
    fn pane_ids_stay_stable_on_removal_and_primary_cannot_be_removed() {
        let mut state = AppState::default();
        assert_eq!(state.view.pane_count(), 1, "default view must contain exactly pane 0");
        assert_eq!(*state.view.camera(PaneId::PRIMARY), Camera::default(), "pane 0 must keep today's default camera");
        assert_eq!(state.view.pane(PaneId::PRIMARY).link, PaneLink::Free, "pane 0 must default to Free");
        assert_eq!(state.view.mirror_plane, [0.0, 0.0, 1.0, 0.0], "default mirror must be the bed plane");

        let primary = Camera { eye: vec3(1.0, -2.0, 3.0), ..Camera::default() };
        *state.view.camera_mut(PaneId::PRIMARY) = primary;
        let synced = PaneLink::Linked { how: LinkHow::Synced, to: PaneId::PRIMARY };
        let through = PaneLink::Linked { how: LinkHow::Through, to: PaneId::PRIMARY };
        let first = state.view.add_pane(synced);
        let last = state.view.add_pane(through);
        assert_eq!((first, last), (PaneId(1), PaneId(2)), "new panes must receive consecutive ids");
        assert_eq!(state.view.pane_count(), 3, "adding two panes must grow the count by two");
        assert_eq!(*state.view.camera(first), primary, "Synced must start with pane 0's current camera");
        assert_eq!(*state.view.camera(last), primary, "Through must start with pane 0's camera before deriving");
        assert_eq!(state.view.pane(first).link, synced, "add_pane must store the requested link");
        let last_camera = Camera { eye: vec3(-4.0, 5.0, 6.0), ..primary };
        *state.view.camera_mut(last) = last_camera;

        state.release_pane(PaneId::PRIMARY);
        assert_eq!(state.view.pane_count(), 3, "removing pane 0 must leave every pane in place");
        assert_eq!(*state.view.camera(PaneId::PRIMARY), primary, "removing pane 0 must preserve its camera");
        state.release_pane(first);
        assert_eq!(state.view.pane_count(), 2, "removing a secondary pane must shrink the count by one");
        assert_eq!(state.view.pane(last).link, through, "a later pane must keep its id and link on removal");
        assert_eq!(*state.view.camera(last), last_camera, "a surviving pane must retain its camera");
        state.release_pane(last);
        state.release_pane(PaneId::PRIMARY);
        assert_eq!(state.view.pane_count(), 1, "removing the last secondary pane and pane 0 must never empty the view");
        assert_eq!(*state.view.camera(PaneId::PRIMARY), primary, "removals must preserve the primary camera");
        assert_eq!(state.view.add_pane(PaneLink::Free), PaneId(1), "the next view reuses the lowest free slot");
    }

    /// A pane shows its own poses (the stage's or a set's), its Case toggle leaves the device's
    /// case parts out of it alone, and the shared layers follow a set only while a pane showing
    /// it is not parked.
    #[test]
    fn a_pane_shows_its_own_poses_and_the_shared_layers_follow_a_drawn_set() {
        let mut state = AppState::default();
        let (part, other) = (ElementId(4), ElementId(5));
        state.plate.parts.push(PlatePart { element: Some(part), printed: false, insert: false, ..Default::default() });
        let lease = state.lease_pane(PaneRole::Device);
        let pane = lease.id();
        state.set_pane_poses(pane, PanePoses::Set(PoseSetId::DEVICE));
        let up: crate::model::state::Pose = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.02]];
        let before = state.pose_set(PoseSetId::DEVICE).revision();
        state.pose_set_mut(PoseSetId::DEVICE).set(part, up);
        let after = state.pose_set(PoseSetId::DEVICE).revision();
        assert_ne!(before, after, "a new pose moves the set's revision");
        state.pose_set_mut(PoseSetId::DEVICE).set(part, up);
        assert_eq!(state.pose_set(PoseSetId::DEVICE).revision(), after, "the same pose again leaves the revision");

        assert_eq!(state.pose_in(pane, part), Some(up), "the device pane shows its set's pose");
        assert_eq!(state.pose_in(pane, other), None, "a part the set leaves out rests in the device pane");
        assert_eq!(state.pose_in(PaneId::PRIMARY, part), None, "the plate pane keeps the stage's poses");
        assert_eq!(state.posed_in(pane), vec![(part, up)], "the device pane's posed parts are its set's");
        assert_eq!(state.shared_poses(), PanePoses::Stage, "a leased pane not drawn yet leaves the shared layers on the stage");
        assert!(!state.assembled_under(state.shared_poses(), part), "a set no drawn pane shows assembles nothing");
        let device = PanePoses::Set(PoseSetId::DEVICE);
        assert!(state.assembled_under(device, part), "the device set assembles its unprinted part");
        assert!(!state.is_ghost_under(device, part), "the assembled part stays out of the device's ghosts");
        assert!(state.is_ghost_under(PanePoses::Stage, part), "the same unprinted part is a ghost on the stage");

        state.view.pane_mut(pane).parked = false;
        assert_eq!(state.shared_poses(), PanePoses::Set(PoseSetId::DEVICE), "a drawn device pane puts the shared layers on its set");
        assert_eq!(state.shared_pose(part), Some(up), "the shared layers draw the set's pose");
        let poses = state.shared_poses();
        assert!(state.assembled_under(poses, part) && !state.assembled_under(poses, other), "the set's parts are assembled, the others not");

        state.device.case = Arc::new([part].into_iter().collect());
        state.apply_core(&ShellAction::SetPaneCase { pane, shown: false });
        assert!(state.case_hidden_in(pane, part), "Case off leaves a case part out of its pane");
        assert!(!state.case_hidden_in(pane, other), "Case off keeps the parts not in the case");
        assert!(!state.case_hidden_in(PaneId::PRIMARY, part), "Case off in one pane keeps the case in the others");
        assert!(state.apply_core(&ShellAction::SetDeviceKit(true)) && state.device.kit, "Kit is the device's mode");
        assert!(state.apply_core(&ShellAction::SetDeviceStep(Some(2))) && state.device.step == Some(2), "the device stops at a build step");
        assert!(state.apply_core(&ShellAction::SetDeviceKit(true)) && state.device.step.is_none(), "Kit leaves the build step");

        lease.park();
        state.drain_released_panes();
        assert_eq!(state.shared_poses(), PanePoses::Stage, "a lease parked without the app state hands the shared layers back");
        assert_eq!(state.pose_in(pane, part), Some(up), "parking keeps the pane on its set");
    }

    #[test]
    fn an_unprinted_part_is_a_ghost_on_the_plate_and_solid_in_the_device_pane() {
        let mut state = AppState::default();
        let part = ElementId(4);
        state.plate.parts.push(PlatePart { element: Some(part), printed: false, insert: false, ..Default::default() });
        let mut pose = crate::model::state::POSE_IDENTITY;
        pose[2][3] = 0.02;
        state.pose_set_mut(PoseSetId::DEVICE).set(part, pose);

        let lease = state.lease_pane(PaneRole::Device);
        let pane = lease.id();
        let action = ShellAction::SetPanePoses { pane, poses: PanePoses::Set(PoseSetId::DEVICE) };
        assert!(state.apply_core(&action), "switching the leased pane to the device set requests a redraw");
        state.view.pane_mut(pane).parked = false;

        assert!(!state.is_drawn_in(part, PaneId::PRIMARY), "the plate pane leaves the unprinted part to its ghost pass");
        assert!(state.is_drawn_in(part, pane), "the device pane draws the same part opaque in its assembly");
        assert!(state.is_drawn(part), "the shared layers see the opaque part in the unparked device pane's set");
    }

    #[test]
    fn editor_leases_reuse_slots_and_the_renderer_moves_only_on_park_or_release() {
        let mut state = AppState::default();
        let first = state.lease_pane(PaneRole::Device);
        let second = state.lease_pane(PaneRole::Device);
        let (a, b) = (first.id(), second.id());
        assert_eq!((a, b), (PaneId(1), PaneId(2)), "editor slots start after Plate's");
        // an Underside view of Plate beside them
        let underside = state.view.add_pane(PaneLink::Linked { how: LinkHow::Flipped, to: PaneId::PRIMARY });
        let underside_camera = *state.view.camera(underside);

        let scene = state.scene_gpu.clone();
        assert!(scene.borrow_mut().take_host(b), "the first pane to draw takes the renderer");
        assert!(!scene.borrow_mut().take_host(a), "another draw cannot evict an idle host");
        assert!(!scene.borrow_mut().take_host(a), "a second draw still cannot reclaim the absent host");
        assert_eq!(scene.borrow().host, Some(b), "the host stays with the pane that skipped a draw");
        let camera = Camera { fov_y_deg: 52.0, ..*state.view.camera(b) };
        *state.view.camera_mut(b) = camera;
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut viewport = cx.with_vm(crate::viewport::FabViewport::script_new);
        viewport.set_pane(&second);
        viewport.park(&mut cx, &mut state);
        assert_eq!(*state.view.camera(b), camera, "parking preserves the editor slot and camera");
        assert_eq!(scene.borrow().host, None, "parking the host returns its renderer lease");
        assert!(scene.borrow_mut().take_host(a), "the next drawing pane takes the parked renderer");
        scene.borrow_mut().hovered_pane = Some(a);
        scene.borrow_mut().navigation_pane = Some(a);
        state.view.hover = Some(RayHit { element: ElementId(0), batch: 0, triangle: 0, t: 1.0,
            point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0), bary: [1.0, 0.0] });

        drop(first);
        state.drain_released_panes();
        let replacement = state.lease_pane(PaneRole::Device);
        assert_eq!(replacement.id(), a, "the lowest free editor slot is reused");
        assert_eq!(scene.borrow().hovered_pane, None, "release clears the hovered pane");
        assert_eq!(state.view.hover, None, "release clears the hit published by that pane");
        assert_eq!(scene.borrow().navigation_pane, None, "release clears the navigation owner");
        assert_eq!(scene.borrow().host, None, "a reused slot cannot inherit the renderer lease");
        assert_eq!(*state.view.camera(b), camera, "reusing a slot preserves the other editor camera");
        assert_eq!(state.view.pane(underside).link, PaneLink::Linked { how: LinkHow::Flipped, to: PaneId::PRIMARY }, "release preserves the underside link");
        assert_eq!(*state.view.camera(underside), underside_camera, "release preserves the underside camera");
    }

    #[test]
    fn insert_hosts_draw_as_glass_unless_disabled_or_ghosted() {
        let mut state = AppState::default();
        state.scene = Arc::new(Scene::from_model(crate::model::fixture::parts(), &mut |_| {}));
        state.plate.parts = vec![
            PlatePart { object: "base".into(), printed: true, ..Default::default() },
            PlatePart { object: "post".into(), insert: true, insert_into: "base".into(), ..Default::default() },
        ];
        state.sync_plate_elements();
        let host = state.plate.parts[0].element.expect("case host has mesh geometry");
        let insert = state.plate.parts[1].element.expect("insert has mesh geometry");

        let poses = state.shared_poses();
        assert!(state.is_glass_under(poses, host), "a case shows its insert through its walls");
        assert!(!state.is_drawn(host), "glass leaves every opaque pass");
        assert!(state.is_drawn(insert) && !state.is_glass_under(poses, insert), "the insert stays opaque");

        state.view.glass = false;
        assert!(state.is_drawn(host) && !state.is_glass_under(poses, host), "the view toggle restores the opaque case");

        state.view.glass = true;
        state.plate.parts[0].printed = false;
        assert!(state.is_ghost_under(poses, host), "an excluded case is a ghost");
        assert!(!state.is_glass_under(poses, host), "ghosts never enter the glass lane");
        assert!(!state.is_drawn(host), "ghosts still leave the opaque pass");
    }

    #[test]
    fn unprinted_parts_draw_as_ghosts_unless_hidden() {
        let mut state = AppState::default();
        let first = ElementId::from_index(0);
        let second = ElementId::from_index(1);
        state.plate.parts = vec![
            PlatePart {
                element: Some(first),
                printed: true,
                ..Default::default()
            },
            PlatePart {
                element: Some(second),
                printed: false,
                ..Default::default()
            },
        ];

        let poses = state.shared_poses();
        assert!(!state.is_ghost_under(poses, first));
        assert!(state.is_ghost_under(poses, second));
        assert!(!state.is_drawn(second));
        assert!(state.is_ghost_drawn_under(poses, second));
        assert!(state.is_drawn(first));

        state.scene_state.set_hidden(second, true);
        assert!(!state.is_ghost_drawn_under(poses, second));
        assert!(!state.ghosts_drawn_under(poses), "no ghost left to draw: the ghost pass stays off");
        // A printed part on its way in (a file dragged over the window) is a ghost too.
        state.plate.parts[0].arriving = true;
        assert!(state.is_ghost_drawn_under(poses, first) && state.ghosts_drawn_under(poses), "an arriving part turns the ghost pass on");
    }

    #[test]
    fn plate_key_focus_follows_redraws_but_never_accepts_a_rename_input() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let list = DrawList::new(&mut cx);
        let area = |rect_id, redraw_id| Area::Rect(makepad_platform::RectArea { draw_list_id: list.id(), rect_id, redraw_id });
        let mut ui = UiState::default();
        assert!(!ui.parts_have_focus(Area::Empty));
        // a Plate view's (pane 0's, another Plate's on pane 2) and the parts list's
        for slot in 0..3 {
            let old = area(slot, 1);
            let new = area(slot, 2);
            match slot {
                0 => ui.set_plate_key(PaneId(0), old),
                1 => ui.parts_key = old,
                _ => ui.set_plate_key(PaneId(2), old),
            }
            assert!(ui.parts_have_focus(old));
            ui.refresh_plate_keys(old, new);
            assert!(ui.parts_have_focus(new));
            assert!(!ui.parts_have_focus(old));
            let rename = area(3, 2);
            assert!(!ui.parts_have_focus(rename));
            ui.refresh_plate_keys(rename, area(3, 3));
            assert!(!ui.parts_have_focus(area(3, 3)));
        }
        // Drawing an unfocused overlay cannot register an arbitrary new key owner.
        ui.refresh_plate_keys(Area::Empty, area(4, 1));
        assert!(!ui.parts_have_focus(area(4, 1)));
    }

    /// Nothing done to Monitor's view reaches the other workspaces', and back.
    #[test]
    fn monitor_has_its_own_playback_and_camera() {
        let mut state = AppState::default();
        state.print.play.active = true;
        state.print.play.layer_hi = 5;
        let design = *state.view.camera(PaneId::PRIMARY);
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Monitor)));
        assert_eq!((state.print.play.layer_hi, *state.view.camera(PaneId::PRIMARY)), (5, design), "Monitor starts where the view is");
        state.print.play.layer_hi = 2;
        state.print.play.color = crate::print::ColorBy::Speed;
        state.view.camera_mut(PaneId::PRIMARY).fov_y_deg = 10.0;
        let monitor = *state.view.camera(PaneId::PRIMARY);
        // Through Mechanics too, which keeps the other workspaces' slice view.
        for w in [Workspace::Design, Workspace::Mechanics, Workspace::Design] {
            assert!(state.apply_core(&ShellAction::SetWorkspace(w)));
            assert_eq!(*state.view.camera(PaneId::PRIMARY), design);
        }
        assert_eq!((state.print.play.layer_hi, state.print.play.color, state.print.play.active), (5, crate::print::ColorBy::Feature, true));
        state.view.camera_mut(PaneId::PRIMARY).fov_y_deg = 20.0;
        let design = *state.view.camera(PaneId::PRIMARY);
        state.apply_core(&ShellAction::SetWorkspace(Workspace::Mechanics));
        state.apply_core(&ShellAction::SetWorkspace(Workspace::Monitor));
        assert_eq!(*state.view.camera(PaneId::PRIMARY), monitor);
        state.apply_core(&ShellAction::SetWorkspace(Workspace::Monitor));
        assert_eq!(*state.view.camera(PaneId::PRIMARY), monitor, "again in Monitor: nothing swaps");
        state.apply_core(&ShellAction::SetWorkspace(Workspace::Mechanics));
        assert_eq!(*state.view.camera(PaneId::PRIMARY), design);
        assert!(!state.print.play.active, "the sim's view has no slice");
        state.apply_core(&ShellAction::SetWorkspace(Workspace::Design));
        assert!(state.print.play.active, "and Design's comes back");
    }

    #[test]
    fn design_can_delete_while_slice_is_running_or_shown_monitor_is_read_only() {
        let mut state = AppState::default();
        state.print.play.active = true;
        state.print.status = crate::print::SliceStatus::Running { progress: 0.5, stage: "Slicing".into() };
        assert!(!state.slice_blocks_edits());
        state.ui.enter(Workspace::Monitor);
        assert!(state.slice_blocks_edits());
        state.ui.enter(Workspace::Design);
        assert!(!state.slice_blocks_edits());
    }


    #[test]
    fn marked_step_blocks_plate_edits_and_admits_tools_only_on_its_installed_scene() {
        let mut state = AppState::default();
        assert!(!state.slice_blocks_edits() && state.pick_tool_block_reason().is_none(), "ordinary Design admits placement and modelling");
        state.steps.chips.push(Default::default());
        state.steps.marker = Some(0);
        state.steps.busy = Some(0);
        assert!(state.slice_blocks_edits(), "the first step request already blocks placement");
        assert!(state.pick_tool_block_reason().is_some(), "a busy step cannot take a command");
        state.plate.whole = Some(Default::default());
        state.steps.shown = Some(0);
        state.steps.busy = None;
        assert!(state.pick_tool_block_reason().is_some(), "shown before scene installation is still busy for picking");
        state.steps.installed = Some(state.scene_revision);
        assert!(state.slice_blocks_edits(), "a displayed step still blocks plate edits");
        assert!(state.pick_tool_block_reason().is_none(), "the installed step admits modelling commands");
        state.steps.shown = None;
        assert!(state.pick_tool_block_reason().is_some(), "a marker cannot use a different shown solid");
        state.steps.shown = Some(0);
        state.scene_revision += 1;
        assert!(state.pick_tool_block_reason().is_some(), "another scene invalidates the installed step");
        state.steps.installed = Some(state.scene_revision);
        state.steps.chips[0].made_in = Some("leg".into());
        assert_eq!(state.pick_tool_block_reason().as_deref(), Some("This step is made inside fn `leg` and has no statement of its own. Change `leg`, or build on what it returns."), "a function-made step explains how to edit it");
        state.steps.chips[0].made_in = None;
        state.ui.enter(Workspace::Monitor);
        assert!(state.pick_tool_block_reason().is_some(), "Monitor cannot issue a modelling command");
        state.ui.enter(Workspace::Design);
        state.steps = Default::default();
        assert!(state.slice_blocks_edits() && state.pick_tool_block_reason().is_some(), "Test prints pieces have a whole plate and no marked step");
        state.plate.whole = None;
        assert!(!state.slice_blocks_edits() && state.pick_tool_block_reason().is_none(), "returning to the whole design restores both kinds of edits");
    }

    /// Framing ignores a stray decode-artifact mesh: a few hundred vertices
    /// far below the plate must not widen the box the camera frames.
    #[test]
    fn framing_bounds_ignore_an_outlier_mesh() {
        let mut scene = Scene::from_model(crate::model::fixture::synthetic_model(20_000, 40), &mut |_| {});
        let honest = framing_bounds(&scene);
        assert!(!aabb_is_empty(&honest));
        assert!(honest.min.z >= scene.bounds.min.z - 1.0 && honest.max.z <= scene.bounds.max.z + 1.0);
        // 3 % of the vertices mirrored to z = -134.
        let stride = crate::model::VERTEX_STRIDE;
        let total: usize = scene.batches.iter().map(|b| b.vertices.len() / stride).sum();
        let n_out = (total * 3 / 100).max(8);
        let mut extra = Vec::with_capacity(n_out * stride);
        for i in 0..n_out {
            let mut v = vec![0.0f32; stride];
            v[0] = (i % 7) as f32;
            v[1] = (i % 5) as f32;
            v[2] = -134.0;
            extra.extend_from_slice(&v);
        }
        scene.batches[0].vertices.extend_from_slice(&extra);
        let framed = framing_bounds(&scene);
        assert!(framed.min.z > -20.0, "outlier leaked into the framing box: {:?}", framed);
        assert!((framed.min.z - honest.min.z).abs() < 2.0 && (framed.max.z - honest.max.z).abs() < 2.0);
    }

    /// A scene of `synthetic_model`'s spheres scaled down to a plate's size in metres, as Fab's
    /// scenes are.
    fn metres_scene() -> Scene {
        let mut scene = Scene::from_model(crate::model::fixture::synthetic_model(20_000, 40), &mut |_| {});
        let stride = crate::model::VERTEX_STRIDE;
        for b in &mut scene.batches {
            for v in b.vertices.chunks_exact_mut(stride) {
                v[0] = 0.15 + v[0] * 0.004;
                v[1] = 0.15 + v[1] * 0.004;
                v[2] *= 0.004;
            }
        }
        scene
    }

    #[test]
    fn a_close_camera_keeps_what_it_looks_at() {
        let plate = Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.35, 0.32, 0.03) };
        // What every backend clips: a point stays while its clip z is within 0..w.
        let kept = |cam: &Camera, p: Vec3f| {
            let c = cam.view_projection(1.0).transform_vec4(vec4(p.x, p.y, p.z, 1.0));
            c.z >= 0.0 && c.z <= c.w
        };
        let wall = vec3(0.128, 0.110, 0.015);
        let mut cam = Camera::default();
        cam.target = wall;
        // A wall at the closest a dolly goes, and the ridge standing out of it towards the eye.
        cam.eye = wall - vec3(0.0, crate::nav::orbit::MIN_DISTANCE, 0.0);
        cam.fit_clip_planes(&plate, 1.0);
        assert!(kept(&cam, wall), "near {}", cam.near);
        assert!(kept(&cam, wall - vec3(0.0, 0.015, 0.0)), "near {}", cam.near);
        // Far off the near plane stays where the depth buffer wants it.
        cam.eye = vec3(0.45, -0.5, 0.35);
        cam.fit_clip_planes(&plate, 1.0);
        assert_eq!(cam.near, 0.02);
    }

    /// Orthographic, zoomed in close on a wall of the plate from inside the plate's box: the eye
    /// stands back behind the box, every corner of it is drawn (its clip z within 0..w), nothing
    /// behind the eye projects, and each pixel's ray starts behind the box, so the wall is the
    /// first thing it meets. The same at rest: the next frame's fit keeps the camera.
    #[test]
    fn an_orthographic_view_holds_the_scene_however_close_it_is() {
        let plate = Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.35, 0.32, 0.03) };
        let kept = |cam: &Camera, p: Vec3f| {
            let c = cam.view_projection(1.5).transform_vec4(vec4(p.x, p.y, p.z, 1.0));
            c.z >= 0.0 && c.z <= c.w
        };
        let wall = vec3(0.128, 0.110, 0.015);
        for (look, what) in [(vec3(0.0, 1.0, 0.0), "along the bed"), (vec3(0.3, 1.0, -0.4), "down onto it"), (vec3(0.0, 0.0, -1.0), "straight down")] {
            let mut cam = Camera { target: wall, up: if look.z == -1.0 { vec3(0.0, 1.0, 0.0) } else { vec3(0.0, 0.0, 1.0) }, ..Camera::default() };
            cam.eye = wall - look.normalize() * crate::nav::orbit::MIN_DISTANCE;
            crate::nav::orbit::set_ortho(&mut cam, true);
            cam.fit_clip_planes(&plate, 1.5);
            for c in corners(&plate) {
                assert!(kept(&cam, c), "{what}: the corner {c:?} clipped: near {}, far {}", cam.near, cam.far);
            }
            assert!(cam.project(cam.eye + (cam.eye - cam.target), 1.5).is_none(), "{what}");
            for ndc in [vec2(0.0, 0.0), vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(1.0, -1.0)] {
                let ray = cam.ray_at_ndc(ndc, 1.5);
                assert!(ray.dir.dot(cam.forward()) > 0.99999, "{what}: the rays are parallel");
                assert!(corners(&plate).iter().all(|c| (*c - ray.origin).dot(ray.dir) > 0.0), "{what}: the ray at {ndc:?} starts inside the plate's box at {:?}", ray.origin);
            }
            let at_rest = cam;
            cam.fit_clip_planes(&plate, 1.5);
            assert_eq!(cam, at_rest, "{what}: the next frame moves the camera");
        }
    }

    /// Orthographic over the bed seen from above, the floor runs past the scene to the view's
    /// edges: toward the eye at the bottom of the view, away at the top. The eye stands back
    /// behind all of the floor the view shows, and the planes hold it, so a view low over the
    /// bed draws its floor to its edges.
    #[test]
    fn an_orthographic_view_holds_the_floor_it_shows() {
        let plate = Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.35, 0.32, 0.03) };
        let aspect = 1.6;
        let mut cam = Camera { target: vec3(0.17, 0.16, 0.0), eye: vec3(0.17, -0.3, 0.12), ..Camera::default() };
        crate::nav::orbit::set_ortho(&mut cam, true);
        cam.ortho_height = 2.0;
        cam.fit_clip_planes(&plate, aspect);
        for ndc in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)] {
            let ray = cam.ray_at_ndc(ndc, aspect);
            let t = -ray.origin.z / ray.dir.z;
            assert!(t > 0.0, "the floor at {ndc:?} is behind the ray's start");
            let floor = ray.origin + ray.dir * t;
            let c = cam.view_projection(aspect).transform_vec4(vec4(floor.x, floor.y, floor.z, 1.0));
            assert!(c.z >= 0.0 && c.z <= c.w, "the floor at {ndc:?} clipped: near {}, far {}", cam.near, cam.far);
        }
    }

    #[test]
    fn an_orthographic_view_holds_the_floor_from_below_and_when_empty() {
        let plate = Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.35, 0.40, 0.15) };
        let aspect = 1.4;
        for (bounds, label) in [(plate, "below box"), (aabb_empty(), "empty scene")] {
            let mut cam = Camera { target: vec3(0.0, 0.0, 0.05), eye: vec3(0.6, -0.6, -0.4), ..Camera::default() };
            crate::nav::orbit::set_ortho(&mut cam, true);
            cam.ortho_height = 1.2;
            cam.fit_clip_planes(&bounds, aspect);
            for ndc in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)] {
                let ray = cam.ray_at_ndc(ndc, aspect);
                let t = -ray.origin.z / ray.dir.z;
                assert!(t > 0.0, "{label}: the floor at {ndc:?} is behind the ray's start (t={t})");
                let floor = ray.origin + ray.dir * t;
                let c = cam.view_projection(aspect).transform_vec4(vec4(floor.x, floor.y, floor.z, 1.0));
                assert!(c.z >= 0.0 && c.z <= c.w, "{label}: the floor at {ndc:?} clipped: near {}, far {}", cam.near, cam.far);
            }
        }
    }

    /// The framing box follows what is there, whatever the scale: no padding in scene units.
    #[test]
    fn framing_bounds_have_no_absolute_pad() {
        let scene = metres_scene();
        let framed = framing_bounds(&scene);
        let extent = aabb_radius(&framed) * 2.0;
        assert!(extent < 0.15, "a box under 15 cm across stays that: {framed:?}");
    }

    /// A low-poly part beside a dense one is few vertices, not a stray: it stays in the box.
    #[test]
    fn framing_bounds_keep_a_low_poly_part() {
        let mut scene = metres_scene();
        let dense = framing_bounds(&scene);
        let stride = crate::model::VERTEX_STRIDE;
        let x = dense.max.x + (dense.max.x - dense.min.x) * 0.5;
        let mut part = vec![0.0f32; stride * 24];
        for v in part.chunks_exact_mut(stride) {
            (v[0], v[1], v[2]) = (x, dense.min.y, dense.min.z);
        }
        scene.batches[0].vertices.extend_from_slice(&part);
        assert_eq!(framing_bounds(&scene).max.x, x);
    }

    /// A part drawn from its field has no vertices, and counts whole.
    #[test]
    fn framing_bounds_keep_a_field_part() {
        let mut scene = metres_scene();
        let field = Aabb { min: vec3(0.5, 0.5, 0.0), max: vec3(0.52, 0.52, 0.3) };
        let id = ElementId(scene.elements.len() as u32);
        scene.elements.push(crate::model::Element { id, name: "field".into(), bounds: aabb_empty(), ranges: Vec::new(), triangle_count: 0 });
        scene.set_field_bounds(id, field);
        assert_eq!(framing_bounds(&scene).max, field.max);
    }

    fn plate_state() -> AppState {
        let mut state = AppState::default();
        state.plate.bed_min = [0.0, 0.0];
        state.plate.bed_max = [350.0, 320.0];
        state.plate.max_height = 325.0;
        state.scene = Arc::new(metres_scene());
        state
    }

    /// Frame All makes the plate large whatever stands on it: its bounding sphere fits the view,
    /// so the whole width of a tall view and about half of a wide one.
    #[test]
    fn frame_all_fills_the_view_with_the_plate() {
        let state = plate_state();
        let bounds = state.frame_all_bounds();
        for aspect in [581.0 / 938.0, 1.0, 16.0 / 9.0] {
            let mut cam = Camera::default();
            cam.frame_bounds(&bounds, aspect);
            let corners = [[0.0, 0.0], [0.35, 0.0], [0.35, 0.32], [0.0, 0.32]].map(|[x, y]: [f32; 2]| cam.project(vec3(x, y, 0.0), aspect).unwrap());
            let span = |f: fn(&Vec3f) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max) - corners.iter().map(f).fold(f32::MAX, f32::min);
            let (wide, tall) = (span(|c| c.x), span(|c| c.y));
            assert!(corners.iter().all(|c| c.x.abs() <= 1.0 && c.y.abs() <= 1.0), "aspect {aspect}: the plate is in view: {corners:?}");
            assert!(wide.max(tall) > 0.9, "aspect {aspect}: the plate takes about half the view or more: {wide} wide, {tall} tall of 2");
        }
    }

    /// Mechanics shows no printer: Frame All looks at the scene alone.
    #[test]
    fn frame_all_in_mechanics_ignores_the_plate() {
        let mut state = plate_state();
        state.ui.enter(Workspace::Mechanics);
        assert_eq!(state.frame_all_bounds().min, framing_bounds(&state.scene).min);
    }

    #[test]
    fn camera_ray_hits_target() {
        let cam = Camera::default();
        let ray = cam.ray_at_ndc(vec2(0.0, 0.0), 1.5);
        let to_target = (cam.target - ray.origin).normalize();
        assert!(ray.dir.dot(to_target) > 0.999, "{:?} vs {:?}", ray.dir, to_target);
    }

    #[test]
    fn project_center_is_origin() {
        let cam = Camera::default();
        let ndc = cam.project(cam.target, 1.5).unwrap();
        assert!(ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4);
        let proj = ViewProjector::new(cam, Rect { pos: dvec2(10.0, 20.0), size: dvec2(300.0, 200.0) });
        let p = proj.project(cam.target).unwrap();
        assert!((p.x - 160.0).abs() < 0.01 && (p.y - 120.0).abs() < 0.01);
    }

    #[test]
    fn frame_bounds_contains_sphere() {
        use fab_elec_view::instruments::{logic::LaneKind, logic_view::LaneSize};

        let mut cam = Camera::default();
        let b = Aabb { min: vec3(-5.0, -5.0, 0.0), max: vec3(5.0, 5.0, 6.0) };
        cam.frame_bounds(&b, 1.6);
        for c in corners(&b) {
            let ndc = cam.project(c, 1.6).unwrap();
            assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{ndc:?}");
        }
        for ortho in [false, true] {
            let camera = Camera { ortho, hung: true, ..cam };
            let view = PlateView {
                camera, preset: Some(PresetView::Isometric),
                // a second Plate view's own camera, by its instance number
                plates: vec![(1, Camera { eye: vec3(0.5, -0.25, 1.5), ortho: !ortho, ..cam }, Some(PresetView::Top))],
                device: Some(Camera { eye: vec3(-1.0, 2.0, 3.0), ortho: !ortho, ..cam }),
                sheet: Some(SavedView2d { center: [19.25, -3.5], px_per_unit: 8.5 }),
                board: Some(SavedView2d { center: [-0.25, 24.0], px_per_unit: 17.75 }),
                // two Scopes, the second written first: each keeps its number
                scopes: vec![
                    (1, ScopeView { order: vec!["clock".into(), "data".into()], take: Some([0.068, 0.122, 0.2]), ..Default::default() }),
                    (0, ScopeView {
                        per_div: Some(0.002),
                        order: vec!["data".into(), "clock".into()],
                        sizes: vec![("data".into(), LaneSize::Large)],
                        kinds: vec![("clock".into(), LaneKind::Digital), ("data".into(), LaneKind::Analog)],
                        take: None,
                    }),
                ],
                selected: vec!["lid".into(), "base".into()], active: Some("lid".into()),
                viewed: Some("lid.cad.splash".into()),
            };
            let text = view.to_file_text();
            assert!(text.contains("Large") && text.contains("Digital") && text.contains("Analog"),
                "lane sizes and kinds are written by name");
            let restored = PlateView::from_file_text(&text).expect("a saved plate view reads back");
            assert_eq!(restored, view);
            assert!(restored.camera.sees(b, 1.6), "the saved camera frames the box");
            let away = Camera { target: camera.eye + (camera.eye - camera.target), ..camera };
            assert!(!away.sees(b, 1.6), "the box is behind the camera");
            assert!(PlateView::from_file_text(&(text + " garbage")).is_none());
        }
        assert!(PlateView::from_file_text("garbage").is_none());
        let legacy = "(cameras: [(n: 0, eye: (1, -2, 3), target: (0, 0, 0), up: (0, 0, 1),
            fov_y_deg: 40, ortho: false, ortho_height: 0.5, near: 0.02, far: 4000)], selected: [])";
        let legacy = PlateView::from_file_text(legacy).expect("a view file without optional cameras reads");
        assert_eq!((legacy.device, legacy.sheet, legacy.board), (None, None, None));
        assert!(legacy.scopes.is_empty(), "a file without scopes opens with fresh Scope views");
        assert!(legacy.plates.is_empty(), "a file of one Plate view opens the others at their own start");
        {
            // restored: the first Plate's camera on pane 0, the second's on the pane its stage
            // leased, a third's kept for its bind; saved again, each by its number
            let mut state = AppState::default();
            let lease = state.lease_pane(PaneRole::Plate);
            let fourth = state.lease_pane(PaneRole::Plate);
            state.view.plate_instances = vec![(1, lease.id()), (3, fourth.id())];
            let second = Camera { eye: vec3(0.5, -0.25, 1.5), ..cam };
            let view = PlateView { plates: vec![(1, second, Some(PresetView::Top)), (2, cam, None)], ..legacy.clone() };
            state.restore_view(&view, true);
            assert_eq!(*state.view.camera(PaneId::PLATE_ZERO), legacy.camera, "the first Plate's camera is pane 0's");
            assert_eq!((*state.view.camera(lease.id()), state.view.pane(lease.id()).preset), (second, Some(PresetView::Top)), "the second Plate's camera is its own pane's");
            assert_eq!(*state.view.camera(fourth.id()), legacy.camera, "a Plate view the file has no camera for opens at the first's");
            assert_eq!(state.view.saved_plates, view.plates, "a Plate view not bound yet keeps its camera for its bind");
            assert_eq!(state.plate_view().plates, vec![(1, second, Some(PresetView::Top)), (3, legacy.camera, None)], "each bound Plate view is saved by its number");
            // a later Plate view's saved camera that sees nothing of the scene at its own aspect
            // (the plate's scripts changed since) frames the plate; one that sees it is kept
            let mut scene = Scene::empty();
            scene.bounds = b;
            state.scene = Arc::new(scene);
            let away = Camera { target: cam.eye + (cam.eye - cam.target), ..cam };
            state.restore_view(&PlateView { camera: cam, plates: vec![(1, away, None), (3, cam, None)], ..legacy.clone() }, true);
            assert_eq!(*state.view.camera(lease.id()), away, "the saved camera goes back as it was");
            assert!(state.restored_frame(lease.id(), 1.6).is_some(), "a later Plate view that sees nothing of the scene frames the plate");
            assert!(state.restored_frame(fourth.id(), 1.6).is_none(), "a later Plate view that sees the scene keeps its camera");
            assert!(state.restored_frame(PaneId::PLATE_ZERO, 1.6).is_none(), "the first Plate view sees the scene");
        }

        let mut state = AppState::default();
        let lease = state.lease_pane(PaneRole::Device);
        state.device.pane = Some(lease.id());
        *state.view.camera_mut(lease.id()) = cam;
        assert_eq!(state.plate_view().device, None, "automatic framing is omitted");
        state.device.placed = true;
        assert_eq!(state.plate_view().device, Some(cam), "a placed camera comes from the Device pane");
        let saved = Camera { ortho: true, ..cam };
        state.device.restore = Some(DeviceRestore::Camera(saved));
        assert_eq!(state.plate_view().device, Some(saved), "a pending restore belongs to the opening plate");
        state.device.restore = Some(DeviceRestore::Frame);
        assert_eq!(state.plate_view().device, None, "a fresh opening supersedes the previous camera");
        state.device.restore = None;
        drop(lease);
        state.drain_released_panes();
        assert_eq!(state.device.pane, None, "the Device view forgets its released slot");
        assert_eq!(state.plate_view().device, Some(cam), "a placed camera survives release of its pane");
    }

    #[test]
    fn sun_is_up_at_noon_in_summer() {
        let s = SkyState {
            time_local: 12.0,
            longitude: 0.0,
            tz_offset: 0.0,
            north_deg: 0.0,
            ..Default::default()
        };
        assert!(s.elevation_deg() > 50.0, "{}", s.elevation_deg());
        let d = s.direction();
        // Northern hemisphere: the sun is to the south (−Y) at noon.
        assert!(d.y < 0.0);
        let night = SkyState {
            time_local: 1.0,
            ..s
        };
        assert!(night.elevation_deg() < 0.0);
    }

    fn angular_error(a: f32, b: f32) -> f32 {
        ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
    }

    fn assert_noaa(case: &str, got: (f32, f32), expected: (f32, f32)) {
        assert!(
            (got.0 - expected.0).abs() <= 0.5,
            "{case}: elevation {got:?} expected {expected:?}"
        );
        assert!(
            angular_error(got.1, expected.1) <= 0.5,
            "{case}: azimuth {got:?} expected {expected:?}"
        );
    }

    #[test]
    fn noaa_reference_golden_colorado() {
        assert_noaa(
            "Golden 2003-10-17 12:30:30 MST",
            noaa_solar_position(
                SkyDate {
                    year: 2003,
                    month: 10,
                    day: 17,
                },
                12.0 + 30.5 / 60.0,
                -7.0,
                39.742476,
                -105.1786,
            ),
            (39.8884, 194.3402),
        );
    }

    #[test]
    fn noaa_reference_greenwich_equinox() {
        assert_noaa(
            "Greenwich 2024-03-20 12:00 UTC",
            noaa_solar_position(
                SkyDate {
                    year: 2024,
                    month: 3,
                    day: 20,
                },
                12.0,
                0.0,
                51.4779,
                0.0,
            ),
            (38.61, 177.65),
        );
    }

    #[test]
    fn ordered_selection_uses_the_clicked_rows_first_element_as_active() {
        let mut state = AppState::default();
        let first = ElementId::from_index(7);
        let second = ElementId::from_index(2);

        assert!(state.apply_core(&ShellAction::SelectSet(vec![first, second])));
        assert_eq!(state.scene_state.selection.active, Some(first));
        assert!(state.scene_state.selection.contains(first));
        assert!(state.scene_state.selection.contains(second));
    }

    /// The Arm and Scan workspaces are experimental (user, 11-20: "keep scan/arms in
    /// experimental"): hidden, nothing switches to them (a shortcut, the wrist, a stale menu row);
    /// offered, each opens independently; turned on, it opens; hidden again while it shows, Design
    /// comes back. The electronics workspaces are always offered.
    #[test]
    fn the_experimental_arm_workspace_opens_only_while_offered() {
        let mut state = AppState::default();
        assert!(!state.ui.arm_shown && !state.workspace_shown(Workspace::Arm) && state.workspace_shown(Workspace::Monitor));
        assert!(!state.ui.scan_shown && !state.workspace_shown(Workspace::Scan));
        assert!(state.workspace_shown(Workspace::Electronics), "the electronics workspaces need no switch");
        assert!(!state.apply_core(&ShellAction::SetWorkspace(Workspace::Arm)));
        assert!(!state.apply_core(&ShellAction::SetWorkspace(Workspace::Scan)));
        assert_eq!(state.ui.kind(), Workspace::Design);
        state.ui.arm_shown = true;
        assert!(state.workspace_shown(Workspace::Arm));
        assert!(!state.workspace_shown(Workspace::Scan));
        assert!(!state.apply_core(&ShellAction::SetWorkspace(Workspace::Scan)));
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Arm)));
        assert_eq!(state.ui.kind(), Workspace::Arm);
        assert!(state.apply_core(&ShellAction::ShowArm(false)));
        assert_eq!(state.ui.kind(), Workspace::Design);
        state.ui.scan_shown = true;
        assert!(state.workspace_shown(Workspace::Scan));
        assert!(!state.workspace_shown(Workspace::Arm));
        assert!(!state.apply_core(&ShellAction::SetWorkspace(Workspace::Arm)));
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Scan)));
        assert_eq!(state.ui.kind(), Workspace::Scan);
        assert!(state.apply_core(&ShellAction::ShowScan(false)));
        assert_eq!(state.ui.kind(), Workspace::Design);
        assert!(!state.ui.scan_shown && !state.workspace_shown(Workspace::Scan));
        assert!(!state.apply_core(&ShellAction::SetWorkspace(Workspace::Scan)));
        // Turning one on offers it and opens it at once.
        assert!(state.apply_core(&ShellAction::ShowArm(true)));
        assert!(state.workspace_shown(Workspace::Arm), "turned on, Arm is offered");
        assert_eq!(state.ui.kind(), Workspace::Arm, "turning Arm on opens it");
        assert!(state.apply_core(&ShellAction::ShowScan(true)));
        assert!(state.workspace_shown(Workspace::Scan), "turned on, Scan is offered");
        assert_eq!(state.ui.kind(), Workspace::Scan, "turning Scan on opens it");
        assert!(state.apply_core(&ShellAction::ShowArm(false)));
        assert_eq!(state.ui.kind(), Workspace::Scan, "turning off a workspace that is not showing keeps the one that is");
        assert!(state.apply_core(&ShellAction::ShowScan(false)));
        assert_eq!(state.ui.kind(), Workspace::Design, "turning off the showing workspace brings Design back");
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Electronics)));
        assert_eq!(state.ui.kind(), Workspace::Electronics, "an electronics workspace opens without a switch");
    }
