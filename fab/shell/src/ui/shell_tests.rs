    use super::*;
    use crate::workspaces::{ListOp, Origin, ShownBy, Workspaces};

    fn register_families(vm: &mut ScriptVm) {
        // The families the app registers (the umbrella's order, fab first): the shell's
        // widgets build on the fab family's controls (FabLabel, FabColorWheel).
        makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
            makepad_widgets_fab::fab_mod,
            makepad_widgets_pickers::pickers_mod,
            makepad_widgets_data::dock_mod,
            makepad_widgets_data::data_mod,
            makepad_widgets_extras::glass_mod,
            makepad_widgets_extras::color_mod,
            makepad_widgets_extras::charts_mod,
            // The Firmware pane's Monitor lines are a LogList.
            makepad_widgets_rich_text::rich_text_mod,
        ]);
    }

    /// A scoped Fab widget in a real semantic frame, with the same action delivery as the app.
    pub(crate) struct PartTest {
        pub cx: Cx,
        pub root: WidgetRef,
        pub state: std::rc::Rc<std::cell::RefCell<AppState>>,
        pub tree: a11y_tree::mirror::Tree,
        window: WindowHandle,
        uid: WidgetUid,
        pass: DrawPass,
        list: DrawList2d,
        overlay: Overlay,
    }

    impl PartTest {
        pub fn new(create: impl FnOnce(&mut ScriptVm) -> WidgetRef) -> Self {
            let state = std::rc::Rc::new(std::cell::RefCell::new(AppState::default()));
            let events = state.clone();
            let mut cx = Cx::new(Box::new(move |cx, event| {
                if let Some(root) = cx.get_global_ref::<WidgetRef>().cloned() {
                    let actions = cx.capture_actions(|cx| root.handle_event(cx, event, &mut Scope::with_data(&mut *events.borrow_mut())));
                    cx.global::<ActionsBuf>().extend(actions);
                }
            }));
            cx.init_cx_os();
            let root = cx.with_vm(|vm| {
                makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
                    makepad_widgets_fab::fab_mod,
                    makepad_widgets_rich_text::rich_text_mod,
                ]);
                crate::theme::script_mod(vm);
                create(vm)
            });
            cx.set_global(root.clone());
            makepad_widgets_core::widget_tree::set_ui_root(&mut cx, &root);
            cx.a11y.set_consumers(a11y_tree::consumer::TEST);
            let window = WindowHandle::new(&mut cx);
            let pass = DrawPass::new(&mut cx);
            let list = DrawList2d::new(&mut cx);
            let overlay = Overlay { draw_list: DrawList::new(&mut cx) };
            Self { cx, root, state, tree: Default::default(), window, uid: WidgetUid::new(), pass, list, overlay }
        }

        pub fn draw(&mut self) {
            self.draw_sized(dvec2(640.0, 480.0));
        }

        pub fn draw_sized(&mut self, size: DVec2) {
            self.cx.redraw_all();
            self.draw_frame(size);
        }

        pub fn draw_incremental(&mut self, size: DVec2) {
            self.draw_frame(size);
        }

        pub fn step_next_frame(&mut self, time: f64) {
            let set: std::collections::HashSet<NextFrame> =
                (0..=self.cx.next_frame_id()).map(NextFrame).collect();
            let ev = Event::NextFrame(NextFrameEvent { set, time, frame: 1 });
            let mut state = self.state.borrow_mut();
            self.root.handle_event(&mut self.cx, &ev, &mut Scope::with_data(&mut *state));
        }

        fn draw_frame(&mut self, size: DVec2) {
            use makepad_draw::cx_draw::CxDraw;
            use makepad_platform::a11y::{semantic_rect, snapshot_rect};
            let cx = &mut self.cx;
            cx.a11y.begin_frame();
            let token = cx.a11y.begin_node(self.uid.0, None);
            cx.a11y.begin_window(self.window.window_id());
            self.pass.set_size(cx, size);
            let event = std::mem::take(&mut cx.new_draw_event);
            {
                let mut draw = CxDraw::new(cx, &event);
                let mut frame = Cx2d::new(&mut draw);
                frame.begin_pass(&self.pass, Some(1.0));
                self.list.begin_always(&mut frame);
                frame.begin_root_turtle(size, makepad_widgets_core::Layout::flow_down());
                self.overlay.begin(&mut frame);
                self.root.draw_all(&mut frame, &mut Scope::with_data(&mut *self.state.borrow_mut()));
                self.overlay.end(&mut frame);
                frame.end_pass_sized_turtle();
                self.list.end(&mut frame);
                frame.end_pass(&self.pass);
            }
            cx.a11y.end_window();
            cx.a11y.end_node(token, a11y_tree::Node { role: a11y_tree::Role::Window, ..Default::default() }, Area::Empty);
            let mut a11y = std::mem::take(&mut cx.a11y);
            a11y.finish_frame(Area::Empty, |_| None, |area| snapshot_rect(&area, cx).map(semantic_rect), |_| None,
                |_, bytes| { self.tree.apply(a11y_tree::wire::decode_update(&bytes).unwrap()); });
            cx.a11y = a11y;
        }

        pub fn named(&self, name: &str) -> &a11y_tree::Node {
            self.tree.nodes.values().find(|node| node.name == name).unwrap_or_else(|| panic!("missing published part {name}"))
        }

        /// The owner's answer before the platform applies fallback (particularly for FOCUS).
        pub fn owner_action<W: Widget + 'static>(&mut self, node: a11y_tree::NodeId, action: a11y_tree::Actions) -> a11y_tree::ActionResult {
            let req = a11y_tree::ActionRequest { req: 1, node, action, arg: a11y_tree::ActionArg::None };
            self.root.borrow_mut::<W>().unwrap().handle_action(&mut self.cx, &req, &mut Scope::with_data(&mut *self.state.borrow_mut()))
        }

        pub fn assert_refused(&mut self, node: a11y_tree::NodeId, action: a11y_tree::Actions, expected: a11y_tree::ActionResult, why: &str) {
            let (result, emitted) = self.act(node, action);
            assert_eq!(result, expected, "{why}: {action:?} on {node:?}");
            assert!(emitted.is_empty(), "{why}: a refused action emits nothing");
        }

        pub fn act(&mut self, node: a11y_tree::NodeId, action: a11y_tree::Actions) -> (a11y_tree::ActionResult, ActionsBuf) {
            use a11y_tree::{ActionArg, ActionRequest, ActionResult};
            self.cx.global::<ActionsBuf>().clear();
            self.cx.dispatch_a11y_action(self.window.window_id(), ActionRequest { req: 1, node, action, arg: ActionArg::None });
            let result = self.cx.take_platform_ops().into_iter().find_map(|op| match op {
                CxOsOp::A11yActionDone { req: 1, result, .. } => Some(ActionResult::from_u8(result)),
                _ => None,
            }).expect("semantic request completed");
            (result, std::mem::take(self.cx.global::<ActionsBuf>()))
        }
    }

    /// A shell on the first electronics workspace (Schematic), with its families and panels
    /// registered as the app does, the state it shows, and the script errors that registration and
    /// the workspace raised.
    fn electronics_shell() -> (Cx, FabShell, AppState, Vec<String>) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut shell = cx.with_vm(|vm| {
            register_families(vm);
            // What the shell's own registration and its panels raise from here on (a draw shader
            // that fails to compile is noted apart from the script errors).
            let _ = vm.take_errors();
            let _ = makepad_widgets_core::makepad_platform::shader_error::take();
            vm.capture_errors();
            crate::script_mod(vm);
            FabShell::script_new_with_default(vm)
        });
        let mut state = AppState::default();
        state.ui.enter(Workspace::Electronics);
        shell.sync_with(&mut cx, &mut state);
        let mut errors = cx.with_vm(|vm| vm.take_errors());
        errors.extend(makepad_widgets_core::makepad_platform::shader_error::take());
        (cx, shell, state, errors)
    }

    #[test]
    fn host_dark_widget_bindings_match_slice_3() {
        use fab_controls::theme::{toned, Palette, HOST_FAMILIES};
        use makepad_widgets_core::desktop_style::{self, StyleSheet};

        fn child(vm: &mut ScriptVm, root: ScriptObject, key: LiveId) -> Option<ScriptObject> {
            if let Some(obj) = vm.value(root, key).as_object() { return Some(obj); }
            vm.vec_with(root, |vm, children| {
                if let Some(kv) = children.iter().find(|kv| kv.key.as_id() == Some(key)) {
                    return kv.value.as_object();
                }
                children.iter().filter(|kv| kv.key.is_nil()).find_map(|kv| {
                    child(vm, kv.value.as_object()?, key)
                })
            })
        }

        fn walk(vm: &mut ScriptVm, root: ScriptObject, host: &str, path: &str) -> ScriptObject {
            path.split('.').fold(root, |obj, key| child(vm, obj, LiveId::from_str(key))
                .unwrap_or_else(|| panic!("{host}: missing {key} in {path}")))
        }

        fn unwrapped(vm: &ScriptVm, value: ScriptValue) -> ScriptValue {
            value.as_object().filter(|&o| vm.heap().as_shader_io(o).is_some())
                .map(|o| vm.heap().proto(o)).unwrap_or(value)
        }

        fn shader_vec4(vm: &mut ScriptVm, value: ScriptValue) -> Vec4f {
            Vec4f::script_from_value(vm, unwrapped(vm, value))
        }

        for family in HOST_FAMILIES {
            let entry = family.sheet(true);
            let host = entry.id;
            let mut cx = Cx::new(Box::new(|_, _| {}));
            cx.init_cx_os();
            cx.with_vm(|vm| {
                desktop_style::install(vm, toned(StyleSheet::load(entry)));
                register_families(vm);
                vm.capture_errors();
                crate::script_mod(vm);
                let errors = vm.take_errors();
                assert!(errors.is_empty(), "{host} shell registration: {errors:?}");

                let theme = vm.module(id!(theme));
                let palette = Palette::resolve(|key| vm.value(theme, LiveId::from_str(key)).as_color(), true);
                let color = |vm: &mut ScriptVm, key| {
                    let value = vm.value(theme, key);
                    assert!(value.as_color().is_some(), "{host}: missing theme.{key}");
                    Vec4f::script_from_value(vm, value)
                };
                let body = color(vm, id!(color_text));
                let hot = color(vm, id!(color_text_hover));
                let dim = color(vm, id!(color_on_surface_variant));
                let on_accent = color(vm, id!(color_text_on_accent));
                let inner_hover = color(vm, id!(color_label_inner_hover));
                let inner_down = color(vm, id!(color_label_inner_down));
                let outer_hover = color(vm, id!(color_label_outer_hover));
                let outer_down = color(vm, id!(color_label_outer_down));
                let action_ink = color(vm, id!(prop_ink_dim));
                let field = color(vm, id!(prop_field));
                let field_hover = color(vm, id!(prop_field_hover));
                let field_active = color(vm, id!(prop_field_active));
                let choice = color(vm, id!(prop_choice_on));
                let hover = color(vm, id!(color_outset_hover));
                let down = color(vm, id!(color_outset_down));
                let accent = color(vm, id!(color_focus));
                let selected = color(vm, id!(color_ctrl_selected));
                let highlight = color(vm, id!(color_bg_highlight));
                assert_eq!(body, Vec4f::from_u32(palette.inks.text), "{host}: palette body");
                assert_eq!(hot, Vec4f::from_u32(0xffffffff), "{host}: dark hot ink must be #ffffff");
                assert_eq!(dim, Vec4f::from_u32(palette.inks.dim), "{host}: palette dim");
                let clear = Vec4f::all(0.0);
                let raw = Vec4f::all(-1.0);
                let white = Vec4f::from_u32(0xffffffff);
                let cam_bg = Vec4f::from_u32(0x000000a0);
                let cam_ink = Vec4f::from_u32(0xffffffd0);
                let fab = vm.module(id!(fab));
                let widgets = vm.module(id!(widgets));
                assert_eq!(vm.value(fab, id!(flat_focus_tint)).as_f64(), Some(0.0), "{host}: fab.flat_focus_tint");
                let icon = walk(vm, widgets, host, "FabIconButton.draw_icon");
                let focus = vm.value(icon, id!(focus_tint));
                assert_eq!(unwrapped(vm, focus).as_f64(), Some(0.0), "{host}: FabIconButton.draw_icon.focus_tint");
                for wid in [id!(ButtonFlat), id!(ButtonFlatter), id!(RadioButtonTabFlat)] {
                    let stock = desktop_style::widget_pixel_key(vm, id!(stock_widgets), wid)
                        .unwrap_or_else(|| panic!("{host}: missing stock {wid}.draw_bg.pixel"));
                    assert_eq!(desktop_style::widget_pixel_key(vm, id!(widgets), wid), Some(stock), "{host}: {wid}.draw_bg.pixel");
                }
                let mut check = |path: &str, fields: &[(&str, Vec4f)]| {
                    let obj = walk(vm, widgets, host, path);
                    for &(field, expected) in fields {
                        let value = vm.value(obj, LiveId::from_str(field));
                        assert!(!value.is_err() && !value.is_nil(), "{host}: missing {path}.{field}");
                        assert_eq!(shader_vec4(vm, value), expected, "{host}: {path}.{field}");
                    }
                };
                let control_ink = [("color", body), ("color_hover", hot), ("color_down", hot), ("color_focus", hot)];
                let accent_ink = [("color", on_accent), ("color_hover", on_accent), ("color_down", on_accent), ("color_focus", on_accent)];
                let flat_face = [("color", clear), ("color_hover", hover), ("color_down", down), ("color_focus", clear)];
                let toggle_icon = [("color", body), ("color_hover", hot), ("color_down", hot), ("color_active", on_accent)];
                let toggle_label = [("color", body), ("color_hover", outer_hover), ("color_down", outer_down), ("color_focus", outer_hover), ("color_active", on_accent)];
                let combo_text = [("color", body), ("color_hover", inner_hover), ("color_down", inner_down), ("color_focus", inner_hover)];
                check("FabButton.draw_bg", &flat_face);
                check("FabButton.draw_text", &control_ink);
                check("FabButtonAccent.draw_bg", &[("color", accent), ("color_hover", accent), ("color_down", highlight), ("color_focus", accent)]);
                check("FabButtonAccent.draw_text", &accent_ink);
                check("FabFlatButton.draw_bg", &flat_face);
                check("FabFlatButton.draw_text", &control_ink);
                check("FabIconButton.draw_bg", &flat_face);
                check("FabIconButton.draw_icon", &control_ink);
                check("FabActionButton.draw_bg", &[("color", clear), ("color_hover", field_hover), ("color_down", field_active), ("color_focus", clear)]);
                check("FabActionButton.draw_icon", &[("color", action_ink), ("color_hover", hot), ("color_down", hot)]);
                check("FabSegmentTab.draw_bg", &[("color", clear), ("color_hover", hover), ("color_down", down), ("color_focus", clear), ("color_active", choice)]);
                check("FabSegmentTab.draw_text", &[("color", body), ("color_hover", hot), ("color_down", hot), ("color_focus", hot), ("color_active", hot)]);
                check("FabSegmentTab.draw_icon", &[("color", body), ("color_hover", hot), ("color_down", hot), ("color_active", hot)]);
                check("FabUnderlineTab.draw_text", &[("color_hover", hot), ("color_down", hot), ("color_focus", hot), ("color_active", hot)]);
                check("FabIconToggle.draw_bg", &[("color", clear), ("color_hover", hover), ("color_down", down), ("color_focus", clear), ("color_active", selected)]);
                check("FabIconToggle.draw_text", &[("color", body), ("color_hover", outer_hover), ("color_down", outer_down), ("color_focus", outer_hover), ("color_active", body)]);
                check("FabIconToggle.draw_icon", &toggle_icon);
                for path in ["FabStage.primary.view_flyout.options_card.sec_display.body.display_grid.o_xray",
                             "FabStage.primary.render_row.modes_row.tests_group.tests_toggle"] {
                    check(&format!("{path}.draw_icon"), &toggle_icon);
                    check(&format!("{path}.draw_text"), &toggle_label);
                }
                check("FabShell.main.dock.Board.status.bar.s_layer.draw_bg", &[("color", field), ("color_hover", field_hover), ("color_down", field_active), ("color_focus", field_hover), ("arrow_color", dim), ("arrow_color_hover", dim)]);
                check("FabShell.main.dock.Board.status.bar.s_layer.input.draw_text", &combo_text);
                check("BenchJackLoad.draw_bg", &[("color", field), ("color_hover", field_hover), ("color_focus", field), ("arrow_color", body), ("arrow_color_hover", inner_hover)]);
                check("BenchJackLoad.input.draw_text", &combo_text);
                check("ElecTransport.controls.length_well.length.draw_bg", &[("color", field), ("color_hover", field), ("color_focus", field), ("arrow_color", body), ("arrow_color_hover", inner_hover)]);
                check("ElecTransport.controls.length_well.length.input.draw_text", &combo_text);
                let head = "FabShell.main.dock.Firmware.head";
                for key in ["statement", "entry", "out"] {
                    check(&format!("{head}.steps.words.{key}.draw_bg"), &flat_face);
                    check(&format!("{head}.steps.words.{key}.draw_text"), &control_ink);
                    check(&format!("{head}.steps.icons.{key}_tip.{key}_icon.draw_icon"), &[("color", raw)]);
                }
                for key in ["fold", "unfold"] {
                    check(&format!("{head}.{key}.draw_icon"), &[("color", raw)]);
                }
                check("FabCameraFloat.card.head.close.draw_bg", &[("color", cam_bg), ("color_hover", hover), ("color_down", down), ("color_focus", clear)]);
                check("FabCameraFloat.card.head.close.draw_icon", &[("color", cam_ink), ("color_hover", hot), ("color_down", hot), ("color_focus", cam_ink)]);
                check("ElecTransport.controls.well.strip", &[("face_selected", choice), ("face_hover", hover)]);
                check("ElecTransport.controls.mute.draw_bg", &[("color", clear), ("color_hover", hover), ("color_active", selected)]);
                check("ElecTransport.controls.mute.draw_text", &[("color", body), ("color_hover", hot), ("color_down", hot), ("color_focus", hot), ("color_active", white)]);
                check("FabTopBar.ends.right.settings.draw_icon", &[("color", body), ("color_hover", hot), ("color_down", hot)]);
                check("FabPartsPanel.list_wrap.list.Row.eye.draw_icon", &[("color", dim)]);
                check("FabInput.draw_bg", &[("border_color", clear), ("border_color_empty", clear), ("border_color_disabled", clear), ("border_color_2", raw)]);
                check("FabSearch.row.input.draw_bg", &[("border_color", clear), ("border_color_empty", clear), ("border_color_disabled", clear), ("border_color_2", raw)]);
                for path in ["FabButton.draw_bg", "FabFlatButton.draw_bg", "FabSegmentTab.draw_bg", "FabIconToggle.draw_bg"] {
                    let obj = walk(vm, widgets, host, path);
                    let border = unwrapped(vm, vm.value(obj, id!(border_size))).as_f64();
                    assert_eq!(border, Some(0.0), "{host}: {path}.border_size");
                }
                let dt = walk(vm, widgets, host, "FabUnderlineTab.draw_text");
                let value = vm.value(dt, id!(color));
                let ink = shader_vec4(vm, value);
                let mid = (dim + body) * 0.5;
                for (a, b) in [(ink.x, mid.x), (ink.y, mid.y), (ink.z, mid.z), (ink.w, mid.w)] {
                    assert!((a - b).abs() <= 1.0 / 255.0, "{host}: FabUnderlineTab.draw_text.color {ink:?} vs {mid:?}");
                }
            });
        }
    }

    /// What `f` asks for applied to the state as the app applies it, and the shell laid out again
    /// from the state (as its next draw would).
    fn run(cx: &mut Cx, shell: &mut FabShell, state: &mut AppState, f: impl FnOnce(&mut Cx, &mut FabShell, &mut AppState)) {
        let actions = cx.capture_actions(|cx| f(cx, shell, state));
        for action in shell_actions(&actions) {
            state.apply_core(action);
        }
        shell.sync_with(cx, state);
    }

    /// `actions` through the shell's event pass, then [`run`]'s way.
    fn act(cx: &mut Cx, shell: &mut FabShell, state: &mut AppState, actions: Vec<Box<dyn ActionTrait>>) {
        run(cx, shell, state, |cx, shell, state| shell.handle_event(cx, &Event::Actions(actions), &mut Scope::with_data(state)));
    }

    /// The default workspace `origin` started as.
    fn of_origin(state: &AppState, origin: Origin) -> WorkspaceId {
        state.ui.workspaces.list.iter().find(|d| d.origin == Some(origin)).map(|d| d.id).expect("the default is in the row")
    }

    fn show(cx: &mut Cx, shell: &mut FabShell, state: &mut AppState, origin: Origin) {
        let id = of_origin(state, origin);
        assert!(state.apply_core(&ShellAction::SwitchWorkspace(id)) || state.ui.workspaces.current == id);
        shell.sync_with(cx, state);
    }

    /// Design, with the parts stacked over the plates (`workspaces::design_with_parts`), as a
    /// person may lay it out.
    fn show_design_with_parts(cx: &mut Cx, shell: &mut FabShell, state: &mut AppState) {
        show(cx, shell, state, Origin::Design);
        let id = state.ui.workspaces.current;
        let def = state.ui.workspaces.list.iter_mut().find(|d| d.id == id).expect("Design is shown");
        def.tree = crate::workspaces::design_with_parts(crate::view_prefs::load_code());
        let def = def.clone();
        shell.update_part_placement(state, Some(&def));
        shell.show_workspace(cx, &def);
    }

    /// The dock and the shell must agree even on tab order, selection and hidden bars.
    fn check_dock(cx: &mut Cx, shell: &FabShell) {
        use makepad_widgets_core::makepad_micro_serde::SerRon;
        let dock = shell.view.dock(cx, ids!(main.dock)).clone_state().unwrap();
        assert_eq!(dock.len(), shell.layout.len());
        for (id, item) in &shell.layout {
            assert_eq!(dock[id].serialize_ron(), item.serialize_ron(), "dock item {id}");
        }
    }

    fn front_of(shell: &FabShell, editor: Editor) -> LiveId {
        let set = shell.set_of_tab(editor.tab()).expect("editor has a tab set");
        let DockItem::Tabs { tabs, selected, .. } = &shell.layout[&set] else { unreachable!() };
        tabs[*selected]
    }

    #[test]
    fn part_editor_switches_between_sidebar_and_tab_with_hysteresis_and_exclusion() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show_design_with_parts(&mut cx, &mut shell, &mut state);
        let saved = state.ui.workspaces.to_ron();
        assert!(!saved.split(|c: char| !c.is_alphanumeric()).any(|word| word == "Part"));
        for (width, offered, was_shown, front) in [
            (1594.0, false, false, Editor::Parts), (1654.0, true, false, Editor::Parts),
            (1644.0, true, false, Editor::Parts), (1634.0, false, false, Editor::Parts),
            (1654.0, true, false, Editor::Parts), (1634.0, false, true, Editor::Part),
        ] {
            shell.width = width;
            state.ui.part_side_shown = was_shown;
            shell.sync_part_placement(&mut cx, &mut state);
            assert_eq!(state.ui.part_side_offered, offered, "shell width {width}");
            assert_eq!(shell.layout.contains_key(&Editor::Part.tab()), !offered);
            assert_eq!(front_of(&shell, Editor::Parts), front.tab());
            if !offered {
                let set = shell.set_of_tab(Editor::Parts.tab()).unwrap();
                assert!(matches!(&shell.layout[&set], DockItem::Tabs { tabs, .. }
                    if tabs == &[Editor::Plates.tab(), Editor::Parts.tab(), Editor::Part.tab()]));
                assert!(!state.ui.part_side_shown);
            }
            check_dock(&mut cx, &shell);
            assert_eq!(state.ui.workspaces.to_ron(), saved, "placement never edits the saved layout");
            assert!(!state.ui.workspaces.unsaved);
        }
    }

    #[test]
    fn part_tab_fallback_covers_test_prints_compact_and_custom_layout_without_parts() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show_design_with_parts(&mut cx, &mut shell, &mut state);
        shell.width = 1920.0;
        for tests in [false, true, false] {
            state.print.test_mode = tests;
            shell.sync_part_placement(&mut cx, &mut state);
            assert_eq!(state.ui.part_side_offered, !tests);
            assert_eq!(shell.layout.contains_key(&Editor::Part.tab()), tests);
            if tests { assert_eq!(shell.part_host, shell.area_of_shown_tab(Editor::Parts.tab())); }
            check_dock(&mut cx, &shell);
        }
        state.test_prints.push(TestPrintView { name: "Test 1".into(), ..Default::default() });
        for open in [true, false] {
            state.ui.tests_sidebar = open;
            shell.sync_part_placement(&mut cx, &mut state);
            assert_eq!(state.ui.part_side_offered, !open);
            assert_eq!(shell.layout.contains_key(&Editor::Part.tab()), open);
            check_dock(&mut cx, &shell);
        }
        shell.width = 560.0;
        shell.narrow = true;
        for (tree, host) in [
            (AreaTree::beside(AreaTree::area(Editor::Viewport), AreaTree::area(Editor::Slicer), 0.5), Editor::Slicer),
            (AreaTree::area(Editor::Viewport), Editor::Viewport),
        ] {
            let mut def = state.ui.workspaces.current().clone();
            def.tree = tree.numbered();
            shell.update_part_placement(&mut state, Some(&def));
            shell.show_workspace(&mut cx, &def);
            assert_eq!(shell.parts_host, def.tree.showing(host));
            assert_eq!(shell.part_host, def.tree.showing(host));
            let set = shell.set_of_tab(Editor::Part.tab()).unwrap();
            assert!(matches!(&shell.layout[&set], DockItem::Tabs { tabs, hide_tab_bar: false, .. }
                if tabs == &[host.tab(), Editor::Parts.tab(), Editor::Part.tab()]));
            check_dock(&mut cx, &shell);
        }
        shell.compact = true;
        shell.width = 480.0;
        let def = state.ui.workspaces.current().clone();
        shell.update_part_placement(&mut state, Some(&def));
        shell.show_workspace(&mut cx, &def);
        assert!(!state.ui.part_side_offered);
        assert_eq!(shell.set_of_tab(Editor::Part.tab()), Some(live_id!(root)));
        for origin in [Origin::Mechanics, Origin::Monitor] {
            show(&mut cx, &mut shell, &mut state, origin);
            shell.sync_part_placement(&mut cx, &mut state);
            assert!(!state.ui.part_side_offered && !shell.layout.contains_key(&Editor::Part.tab()));
            check_dock(&mut cx, &shell);
        }
    }

    #[test]
    fn part_tab_press_in_compact_keeps_its_area_and_selection() {
        fn pick_here(cx: &mut Cx, shell: &mut FabShell, state: &AppState, from: LiveId, area: AreaId) {
            shell.open_area_menu(cx, from, Rect::default(), Some(state));
            shell.area_menu_picked(cx, LiveId(area.0 as u64 ^ HERE_ROW), Some(state));
        }
        fn select(cx: &mut Cx, shell: &mut FabShell, tab: LiveId) {
            shell.view.dock(cx, ids!(main.dock)).select_tab(cx, tab);
            shell.tab_pressed(cx, tab, None);
        }
        fn root_tabs(shell: &FabShell) -> (&[LiveId], usize) {
            let DockItem::Tabs { tabs, selected, .. } = &shell.layout[&live_id!(root)] else {
                panic!("compact root must hold a tab set");
            };
            (tabs, *selected)
        }
        fn check_selections(shell: &FabShell) {
            for (set, item) in &shell.layout {
                if let DockItem::Tabs { tabs, selected, .. } = item {
                    assert!(*selected < tabs.len(), "tab set {set} must have a selection in range");
                }
            }
        }

        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show_design_with_parts(&mut cx, &mut shell, &mut state);
        shell.compact = true;
        shell.narrow = true;
        shell.width = 480.0;
        let def = state.ui.workspaces.current().clone();
        let ws = def.id;
        let plate = Editor::Viewport.tab();
        let plates = Editor::Plates.tab();
        let parts = Editor::Parts.tab();
        let part = Editor::Part.tab();
        let plate_area = def.tree.area_of_tab(plate).expect("Design has a Plate area");
        let parts_area = def.tree.area_of_tab(parts).expect("Design has a Parts area");
        shell.update_part_placement(&mut state, Some(&def));
        shell.show_workspace(&mut cx, &def);

        pick_here(&mut cx, &mut shell, &state, plate, parts_area);
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(root_tabs(&shell).0, &[plates, parts, part], "Areas here shows the Parts stack with Part after Parts");
        check_dock(&mut cx, &shell);

        let pressed = shell.press_area(DropPart::Tab, part);
        assert_eq!(pressed, Some(parts_area), "pressing the transient Part tab keeps its Parts area");
        shell.pressed_area = pressed.map(|area| (ws, area));
        select(&mut cx, &mut shell, part);
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(front_of(&shell, Editor::Parts), part, "the pressed Part tab stays in front");
        assert_eq!(shell.alone(shell.areas.as_ref().unwrap()), Some(parts_area), "the Parts area stays in use after the press");
        check_dock(&mut cx, &shell);

        assert!(state.apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics)), "Design switches to Mechanics");
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(!shell.layout.contains_key(&part), "Mechanics closes the transient Part tab");
        check_selections(&shell);
        check_dock(&mut cx, &shell);
        assert!(state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design)), "Mechanics switches back to Design");
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(root_tabs(&shell).0, &[plates, parts, part], "returning to Design puts Part after Parts");
        assert_eq!(front_of(&shell, Editor::Parts), parts, "Parts stays in front of the returning Part tab");
        check_dock(&mut cx, &shell);

        select(&mut cx, &mut shell, part);
        pick_here(&mut cx, &mut shell, &state, part, plate_area);
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(shell.part_host, Some(plate_area), "Part follows Areas here to the Plate area");
        assert_eq!(root_tabs(&shell).0, &[plate, part], "the Plate stack holds Plate and Part");
        assert_eq!(front_of(&shell, Editor::Viewport), part, "Part stays in front on the Plate stack");
        check_selections(&shell);
        check_dock(&mut cx, &shell);
        pick_here(&mut cx, &mut shell, &state, part, parts_area);
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(root_tabs(&shell).0, &[plates, parts, part], "returning to the Parts area restores its stack");
        check_dock(&mut cx, &shell);

        select(&mut cx, &mut shell, plates);
        select(&mut cx, &mut shell, part);
        shell.pressed_area = None;
        assert_eq!(shell.alone(shell.areas.as_ref().unwrap()), Some(plate_area), "clearing the press makes Plate the preferred compact area");
        assert_eq!(shell.part_host, Some(parts_area), "before the sync Part still belongs to the Parts area");
        assert!(state.apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics)), "Mechanics closes Part in the old host");
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(root_tabs(&shell), (&[plates, parts][..], 0), "closing Part restores Plates from the old host");
        check_dock(&mut cx, &shell);

        shell.pressed_area = Some((ws, parts_area));
        assert!(state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design)), "Design reopens Part in the Parts area");
        shell.sync_part_placement(&mut cx, &mut state);
        select(&mut cx, &mut shell, part);
        shell.part_host = None;
        shell.pressed_area = None;
        assert!(state.apply_core(&ShellAction::SetPlateMode(PlateMode::Mechanics)), "Mechanics closes Part without a known host");
        shell.sync_part_placement(&mut cx, &mut state);
        assert_eq!(root_tabs(&shell), (&[plates, parts][..], 1), "a missed restore clamps selection to Parts");
        check_dock(&mut cx, &shell);
    }

    #[test]
    fn part_tab_transient_stays_independent_without_analysis_dock_tab() {
        use crate::ui::popover::{ui_actions, FabUiAction};
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show_design_with_parts(&mut cx, &mut shell, &mut state);
        assert!(state.ui.workspaces.current().tree.showing(Editor::Analysis).is_none(), "Design no longer hosts a separate Analysis dock tab");
        shell.width = 1594.0;
        shell.relayout(&mut cx);
        shell.sync_part_placement(&mut cx, &mut state);
        shell.drag_tab(Editor::Part.tab());
        assert!(shell.drag.is_none());
        let actions = cx.capture_actions(|cx| shell.show_panel(cx, Editor::Part));
        assert!(shell_actions(&actions).next().is_none());
        assert_eq!(front_of(&shell, Editor::Parts), Editor::Part.tab());
        let menu = cx.capture_actions(|cx| shell.open_area_menu(cx, Editor::Part.tab(), Rect::default(), Some(&state)));
        assert!(ui_actions(&menu).any(|a| matches!(a, FabUiAction::OpenMenu { owner, items, .. }
            if *owner == AREA_MENU
                && !items.iter().any(|row| matches!(row.id, id if id == TOOLS || id == CLOSE_TAB || id == CLOSE_AREA || id == SPLIT_RIGHT || id == SPLIT_DOWN || id == MAXIMIZE || id == RESTORE))
                && !items.iter().any(|row| row.label == "Swap with"))));
        shell.view.dock(&mut cx, ids!(main.dock)).select_tab(&mut cx, Editor::Part.tab());
        shell.tab_pressed(&mut cx, Editor::Part.tab(), Some(&state));
        assert_eq!(front_of(&shell, Editor::Part), Editor::Part.tab());
        // Removing Part restores the real selected tab in Parts cleanly.
        state.ui.part_sidebar = false;
        shell.width = 1654.0;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(state.ui.part_sidebar);
        assert_eq!(front_of(&shell, Editor::Parts), Editor::Parts.tab());
        assert!(!shell.layout.contains_key(&Editor::Analysis.tab()));
        check_dock(&mut cx, &shell);
        let actions = cx.capture_actions(|cx| shell.show_panel(cx, Editor::Part));
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::PartSidebar(true)))));
        assert!(shell_actions(&actions).next().is_none());
    }

    #[test]
    fn analysis_is_3d_viewport_mode_without_dock_tab() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show(&mut cx, &mut shell, &mut state, Origin::Design);
        assert!(state.ui.workspaces.current().tree.showing(Editor::Parts).is_none(), "Design's default holds no Parts");
        assert!(state.ui.workspaces.current().tree.showing(Editor::Analysis).is_none(), "Design's default omits retired Analysis dock tab");
        assert!(!shell.layout.contains_key(&Editor::Analysis.tab()));

        // Requesting Analysis panel routes directly to the 3D viewport's Analysis mode.
        let actions = cx.capture_actions(|cx| shell.show_panel(cx, Editor::Analysis));
        for a in shell_actions(&actions) {
            state.apply_core(a);
        }
        assert!(state.analysis_mode(), "show_panel(Analysis) activates 3D Analysis mode");
        assert_eq!(state.print.overlay, fab_printability::SurfaceOverlay::All);
        assert!(state.ui.analysis_sidebar, "floating printability sidebar opens");
        check_dock(&mut cx, &shell);
    }

    #[test]
    fn electronics_device_body_controls_its_leased_pane_and_kit() {
        use makepad_widgets_core::radio_button::RadioButtonAction;
        use std::sync::Arc;

        let (mut cx, mut shell, mut ui_state, _) = electronics_shell();
        cx.with_vm(|vm| vm.capture_errors());
        run(&mut cx, &mut shell, &mut ui_state, |cx, shell, _| shell.show_panel(cx, Editor::Device));
        let errors = cx.with_vm(|vm| vm.take_errors());
        assert!(errors.is_empty(), "the device editor loads without a script error: {errors:#?}");
        let body = shell.view.dock(&cx, ids!(main.dock)).item(Editor::Device.tab());
        assert!(body.borrow::<FabDevice3d>().is_some(), "the Electronics layout creates a Device 3D body");

        let mut state = AppState::default();
        state.scene = Arc::new(Scene::from_model(crate::model::fixture::parts(), &mut |_| {}));
        let part = state.scene.elements[0].id;
        Arc::make_mut(&mut state.device.case).insert(part);
        let clicks = cx.capture_actions(|cx| {
            for id in [ids!(case), ids!(kit)] {
                cx.widget_action(body.widget(cx, id).widget_uid(), RadioButtonAction::Clicked);
            }
        });
        let actions = cx.capture_actions(|cx| body.handle_event(cx, &Event::Actions(clicks), &mut Scope::with_data(&mut state)));
        let pane = shell_actions(&actions).find_map(|action| match action {
            ShellAction::SetPaneCase { pane, shown: false } => Some(*pane),
            _ => None,
        }).expect("Case targets the device editor's pane");
        assert_eq!(state.pane_poses(pane), PanePoses::Set(PoseSetId::DEVICE), "the editor leases a pane showing device poses");
        for action in shell_actions(&actions) {
            state.apply_core(action);
        }
        assert!(!state.is_drawn_in(part, pane), "Case off hides the case part in the device pane");
        assert!(state.is_drawn_in(part, crate::api::PaneId::PRIMARY), "the plate pane still draws the case part");
        assert!(state.device.kit, "the Kit segment sets the shared device to kit mode");
    }

    #[test]
    fn the_electronics_panels_are_registered_panel_kinds() {
        let (mut cx, mut shell, mut state, errors) = electronics_shell();
        assert!(errors.is_empty(), "the shell and its Electronics panels load without a script or draw shader error: {errors:#?}");
        let dock = shell.view.dock(&cx, ids!(main.dock));
        let transport = dock.item(Editor::Transport.tab());
        assert!(transport.widget(&cx, ids!(recorder)).borrow::<fab_elec_view::live::transport::ElecTransport>().is_some()
            && transport.child(id!(controls)).borrow::<ElecControlsStrip>().is_some(),
            "the Transport editor holds the recorder under the controls header");
        assert!(dock.item(Editor::Circuit.tab()).widget(&cx, ids!(lib_open.library)).borrow::<fab_elec_view::library::LibraryPanel>().is_some(),
            "the Schematic's Library float holds the electronics library panel");
        assert!(dock.item(Editor::Scope.tab()).borrow::<fab_elec_view::instruments::logic_view::LogicScope>().is_some(),
            "Electronics creates the registered Scope as a panel of its dock");
        show(&mut cx, &mut shell, &mut state, Origin::DeviceScope);
        let controls = dock.item(Editor::BoardControls.tab());
        assert!(controls.widget(&cx, ids!(body.panel)).borrow::<fab_elec_view::instruments::controls_panel::ControlsPanel>().is_some(),
            "Device + Scope gives the run board's controls their own editor");
        // the Firmware workspace, then the Bench one
        show(&mut cx, &mut shell, &mut state, Origin::Firmware);
        let dock = shell.view.dock(&cx, ids!(main.dock));
        let firmware = dock.item(Editor::Firmware.tab());
        assert!(firmware.borrow::<fab_elec_view::firmware::FirmwarePane>().is_some(),
            "Electronics creates the registered Firmware pane as a panel of its dock");
        assert!(!firmware.widget(&cx, ids!(state.at)).is_empty() && !firmware.widget(&cx, ids!(state.regs)).is_empty(),
            "the Firmware pane holds the device's state panel");
        use fab_elec_view::live::fw_steps::FwSteps;
        assert!(firmware.widget(&cx, ids!(head.steps)).borrow::<FwSteps>().is_some(),
            "the Firmware pane's head holds the firmware steps");
        show(&mut cx, &mut shell, &mut state, Origin::Bench);
        let dock = shell.view.dock(&cx, ids!(main.dock));
        assert!(dock.item(Editor::Bench.tab()).borrow::<fab_elec_view::instruments::bench_setup::BenchSetup>().is_some(),
            "Electronics creates the registered Bench as a panel of its dock");
        // the panels' draw shaders compiled as the workspaces were shown
        let mut errors = cx.with_vm(|vm| vm.take_errors());
        errors.extend(makepad_widgets_core::makepad_platform::shader_error::take());
        assert!(errors.is_empty(), "the Device + Scope, Firmware and Bench layouts load without a script or draw shader error: {errors:#?}");
    }

    /// The transport's Setup popover hangs above its button, so a live status that grew a row as
    /// its numbers changed moved every control in it, several times a second, out from under the
    /// pointer. Its status keeps its size, and each row its place, whatever the run says.
    #[test]
    fn the_setup_status_keeps_its_size_whatever_the_run_says() {
        use fab_elec_view::live::sim::{LiveLimit, LiveSplit, LiveStatus};
        use fab_elec_view::live::transport::StatusLines;
        use makepad_widgets_core::makepad_draw::cx_draw::CxDraw;
        let (mut cx, _shell, _, _) = electronics_shell();
        let root = cx.with_vm(|vm| {
            let value = vm.eval(script! {
                use mod.prelude.widgets_internal.*
                use mod.widgets.*
                View{width: 220 height: Fit flow: Down status := ElecSetupStatus{}}
            });
            WidgetRef::script_from_value(vm, value)
        });
        let (pass, mut list) = (DrawPass::new(&mut cx), DrawList2d::new(&mut cx));
        let rows = [ids!(status), ids!(status_run), ids!(status_speed), ids!(status_steps), ids!(share_solver), ids!(share_scope), ids!(share_emulator)];
        // the rows as the popover shows them, drawn as a window draws a frame
        let mut frame = |cx: &mut Cx, lines: &StatusLines| -> Vec<Rect> {
            lines.show(cx, &root.widget(cx, ids!(status)));
            let size = dvec2(220.0, 200.0);
            pass.set_size(cx, size);
            cx.redraw_all();
            let event = std::mem::take(&mut cx.new_draw_event);
            {
                let mut draw = CxDraw::new(cx, &event);
                let mut cx2d = Cx2d::new(&mut draw);
                cx2d.begin_pass(&pass, Some(1.0));
                list.begin_always(&mut cx2d);
                cx2d.begin_root_turtle(size, makepad_widgets_core::Layout::flow_down());
                root.draw_all(&mut cx2d, &mut Scope::empty());
                cx2d.end_pass_sized_turtle();
                list.end(&mut cx2d);
                cx2d.end_pass(&pass);
            }
            rows.iter().map(|id| root.widget(cx, *id).area().rect(cx)).collect()
        };
        // the run the person watched jump: continuous, about real time, the solver holding it back
        let mut running = StatusLines::default();
        running.write(&LiveStatus {
            playing: true, continuous: true, t: 2.84, rate_achieved: Some(1.0), limited_by: Some(LiveLimit::Solver), res: 100e-6,
            split: Some(LiveSplit { solver: 0.54, scope: 0.43, emulator: 0.03 }), ..LiveStatus::default()
        }, None);
        let long = "re-rendering · 1.45 / 2.00 s · an edit whose name is far wider than the popover · from 1.20 s".to_string();
        let longest = StatusLines {
            run: long.clone(), run_tip: long, speed: "0.0123× real time · emulator".into(), steps: "res 37.5 µs · 888 timing cells".into(), steps_tip: String::new(),
            shares: ["solver 100 %", "scope 100 %", "emulator 100 %"].map(String::from),
        };
        let at_rest = frame(&mut cx, &StatusLines::default());
        assert!(at_rest.iter().all(|r| r.size.x > 0.0 && r.size.y > 0.0), "the status draws each of its rows, empty ones too: {at_rest:?}");
        assert!(at_rest[1..].iter().all(|r| r.size.y == at_rest[1].size.y), "every row is one line high: {at_rest:?}");
        for (case, lines) in [("the run", &running), ("the longest lines", &longest), ("at rest again", &StatusLines::default())] {
            assert_eq!(frame(&mut cx, lines), at_rest, "{case}: the status and each of its rows keep their rects (status, run, speed, steps, shares)");
        }
    }

    /// A wire clicked (`OpenInScope`) changes no layout; a Scope button (`ShowInScope`) in a
    /// workspace without a Scope brings one forward in an area; Follow AI brings forward the first
    /// workspace that shows what an outside edit changed.
    #[test]
    fn a_wire_click_keeps_the_layout_a_scope_button_shows_the_scope_and_follow_ai_follows_outside_edits() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        let map = |cx: &Cx, shell: &FabShell| shell.view.dock(cx, ids!(main.dock)).clone_state().expect("the dock has a state");
        show(&mut cx, &mut shell, &mut state, Origin::Board3d);
        let before = map(&cx, &shell);
        assert!(!before.contains_key(&Editor::Scope.tab()), "Board + 3D shows no Scope");
        act(&mut cx, &mut shell, &mut state, vec![Box::new(fab_elec_view::live::flags::OpenInScope("led0".into()))]);
        assert_eq!(panels_in(&map(&cx, &shell)), panels_in(&before), "a wire clicked changes nothing on screen");
        act(&mut cx, &mut shell, &mut state, vec![Box::new(fab_elec_view::instruments::logic_view::ShowInScope("led0".into()))]);
        let after = map(&cx, &shell);
        assert!(shell.areas.as_ref().is_some_and(|t| t.showing(Editor::Scope).is_some()) && after.contains_key(&Editor::Scope.tab()),
            "a Scope button brings a Scope forward in an area");
        // Follow AI: an edit from outside the app brings the first workspace that shows it forward
        let edit = |editors: &[ElecEditor]| -> Vec<Box<dyn ActionTrait>> {
            vec![Box::new(ElecOutsideEdit { origin: fab_elec_view::live::views::EditOrigin::Disk, label: String::new(), sites: vec![], editors: editors.to_vec(), lines: vec![] })]
        };
        act(&mut cx, &mut shell, &mut state, edit(&[ElecEditor::Firmware]));
        assert_eq!(panels_in(&map(&cx, &shell)), panels_in(&after), "with Follow AI off an outside edit moves nothing");
        assert!(state.apply_core(&ShellAction::FollowAi(true)));
        act(&mut cx, &mut shell, &mut state, edit(&[ElecEditor::Firmware]));
        assert_eq!(state.ui.workspaces.current, of_origin(&state, Origin::Firmware), "an outside edit of the Firmware brings the Firmware workspace forward");
        assert!(map(&cx, &shell).contains_key(&Editor::Firmware.tab()), "and lays it out");
        act(&mut cx, &mut shell, &mut state, edit(&[ElecEditor::Board, ElecEditor::Firmware]));
        assert_eq!(state.ui.workspaces.current, of_origin(&state, Origin::Firmware), "an edit the shown workspace shows moves nothing");
        act(&mut cx, &mut shell, &mut state, edit(&[ElecEditor::Bench]));
        assert_eq!(state.ui.workspaces.current, of_origin(&state, Origin::Bench), "an outside edit of the Bench brings the Bench workspace forward");
    }

    /// The electronics workspaces: each shows its arrangement over the recorder; an area edit and
    /// a sash moved stay with the workspace across a switch (as in Blender), and the file keeps
    /// only what was changed; Reset puts its default back; Duplicate keeps a copy beside it,
    /// shown; a rename names it. An editor no area holds, brought forward, joins the area of its
    /// nearest default neighbour, else the area asked from, never covering a view; the Part
    /// panel's Parameters button, offered while no area shows Parameters, brings it so.
    #[test]
    fn workspaces_keep_their_edits_and_sizes_reset_duplicate_and_rename() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        let map = |cx: &Cx, shell: &FabShell| shell.view.dock(cx, ids!(main.dock)).clone_state().expect("the dock has a state");
        show(&mut cx, &mut shell, &mut state, Origin::SchematicBoard);
        let crossprobe = map(&cx, &shell);
        assert_eq!(panels_in(&crossprobe), vec![Editor::Board, Editor::Circuit, Editor::Scope, Editor::Transport],
            "Schematic | Board shows the Schematic, the Board and the Scope over the recorder");
        assert!(matches!(crossprobe.get(&live_id!(root)), Some(DockItem::Splitter { axis: SplitterAxis::Vertical, align: SplitterAlign::FromB(_), .. })),
            "the recorder's area is pinned at the bottom");
        let tree = |shell: &FabShell| shell.areas.clone().expect("an areas workspace shows");
        let original = tree(&shell);
        let board = original.showing(Editor::Board).expect("the Board has an area");
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditAreas(WorkspaceOp::Close { area: board })));
        assert!(!map(&cx, &shell).contains_key(&Editor::Board.tab()), "closing the Board's area takes it off screen");
        show(&mut cx, &mut shell, &mut state, Origin::Schematic);
        show(&mut cx, &mut shell, &mut state, Origin::SchematicBoard);
        assert!(!map(&cx, &shell).contains_key(&Editor::Board.tab()), "an area edit stays with its workspace across a switch");
        // a sash dragged, as the dock reports it
        let split = tree(&shell).sizes().iter().map(|(id, _)| *id).find(|id| *id != tree(&shell).id()).expect("a split of the areas'");
        let dock = shell.view.dock(&cx, ids!(main.dock));
        dock.set_splitter_align(&mut cx, split.split_live_id(), SplitterAlign::Weighted(0.3), true);
        let moved = cx.capture_actions(|cx| cx.widget_action(dock.widget_uid(),
            DockAction::SplitPanelChanged { panel_id: split.split_live_id(), axis: SplitterAxis::Vertical, align: SplitterAlign::Weighted(0.3) }));
        act(&mut cx, &mut shell, &mut state, moved);
        show(&mut cx, &mut shell, &mut state, Origin::Schematic);
        show(&mut cx, &mut shell, &mut state, Origin::SchematicBoard);
        let align = |cx: &Cx, shell: &FabShell| match map(cx, shell).get(&split.split_live_id()) { Some(DockItem::Splitter { align: SplitterAlign::Weighted(w), .. }) => Some(*w), _ => None };
        assert_eq!(align(&cx, &shell), Some(0.3), "a workspace keeps the sash positions it was left at");
        // Save the edited layout and another workspace with Scope 2 left of Scope.
        let mut saved = state.ui.workspaces.clone();
        let scope = |n| AreaTree::Area { id: AreaId(0), tabs: vec![Instance { editor: Editor::Scope, n }], selected: 0 };
        saved.list[0].tree = AreaTree::beside(scope(1), scope(0), 0.5);
        let text = saved.to_ron();
        assert_eq!(text.matches("tree:").count(), 2, "only the changed workspaces' areas are written:\n{text}");
        let read = Workspaces::from_ron(&text).expect("the file reads back");
        assert!(read.list.iter().map(|d| d.tree.clone()).eq(saved.list.iter().map(|d| d.tree.clone().numbered())), "each workspace reads back as it was");
        let scope_numbers = |row: &Workspaces| row.list[0].tree.instances().into_iter().map(|(_, i)| i.n).collect::<Vec<_>>();
        assert_eq!(scope_numbers(&read), [1, 0], "Scope 2 stays left of Scope across a save and load");
        saved.list[0].tree = AreaTree::beside(scope(0), AreaTree::beside(scope(2), scope(2), 0.5), 0.5);
        let repaired = Workspaces::from_ron(&saved.to_ron()).expect("a file with duplicate Scope numbers reads back");
        assert_eq!(scope_numbers(&repaired), [0, 2, 1], "the later duplicate takes the lowest free Scope number");
        let plate2 = Instance { editor: Editor::Viewport, n: 1 };
        saved.list[0].tree = AreaTree::Area { id: AreaId(0), tabs: vec![plate2], selected: 0 };
        let lone = Workspaces::from_ron(&saved.to_ron()).expect("a workspace of Plate 2 alone reads back");
        assert_eq!(lone.list[0].tree.instances().into_iter().map(|(_, i)| i).collect::<Vec<_>>(), [plate2], "Plate 2 alone stays Plate 2");
        assert!(!lone.instance_state(plate2).tools, "a later Plate view opens with its rails folded");
        let plate = Instance::first(Editor::Viewport);
        assert!(!text.contains("instances:"), "default shelves need no file entry");
        assert_eq!(read.instance_state(plate), crate::workspaces::InstanceState::default(),
            "a file without instances uses the default shelf state");
        let tools = |shown| ShellAction::EditWorkspaces(ListOp::Region { instance: plate, tools: Some(shown), left: None });
        let revision = state.ui.workspaces.instance_rev;
        assert!(state.apply_core(&tools(false)), "the Plate shelf folds");
        assert!(!state.apply_core(&tools(false)), "folding a folded shelf changes nothing");
        assert_eq!(state.ui.workspaces.instance_rev, revision + 1, "only a changed shelf advances the revision");
        let folded = Workspaces::from_ron(&state.ui.workspaces.to_ron()).expect("the file with a folded shelf reads back");
        assert!(!folded.instance_state(plate).tools, "the Plate shelf stays folded across a restart");
        let id = state.ui.workspaces.current;
        let edited = state.ui.workspaces.current().tree.clone();
        assert!(!read.can_undo(id), "loading the saved row starts a fresh layout history");
        assert!(state.apply_core(&ShellAction::EditWorkspaces(ListOp::Reset(id))));
        shell.sync_with(&mut cx, &mut state);
        assert!(map(&cx, &shell).contains_key(&Editor::Board.tab()) && align(&cx, &shell) != Some(0.3),
            "Reset puts the default's areas and sashes back");
        let undo = ShellAction::EditWorkspaces(ListOp::UndoLayout(id));
        assert!(state.apply_core(&undo), "Reset records the previous layout");
        assert_eq!(state.ui.workspaces.current().tree, edited, "undoing Reset restores the edited areas and sash");
        assert!(state.apply_core(&undo), "closing the Board's area records a layout change");
        shell.sync_with(&mut cx, &mut state);
        assert_eq!(tree(&shell), original, "undoing Close lays out the original tree again");
        assert!(!state.ui.workspaces.instance_state(plate).tools, "undoing the layouts leaves the Plate shelf folded");
        assert!(!state.ui.workspaces.can_undo(id), "dragging the sash outside a group adds no undo entry");
        assert!(state.apply_core(&tools(true)) && !state.ui.workspaces.to_ron().contains("instances:"),
            "restoring the default shelf removes its file entry");

        state.apply_core(&ShellAction::LayoutGroup(true));
        let resize = WorkspaceOp::Resize { split: original.id(), align: SplitterAlign::Weighted(0.4) };
        assert!(state.apply_core(&ShellAction::EditAreas(resize)), "the grouped resize moves the root sash");
        assert!(state.apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: Some(board) })), "the group maximizes the Board");
        state.apply_core(&ShellAction::LayoutGroup(false));
        assert!(state.apply_core(&undo), "the group records one layout change");
        assert_eq!(state.ui.workspaces.current().tree, original, "undoing the group restores the sash from before its first edit");
        assert_eq!(state.ui.workspaces.current().maximized, None, "the same undo restores the maximized state");
        assert!(!state.ui.workspaces.can_undo(id), "one undo exhausts the two-edit group");
        assert!(state.apply_core(&ShellAction::EditWorkspaces(ListOp::Duplicate(id))));
        shell.sync_with(&mut cx, &mut state);
        let at = state.ui.workspaces.position(id).expect("the original stays");
        let copy = &state.ui.workspaces.list[at + 1];
        assert!(copy.id == state.ui.workspaces.current && copy.name == "Schematic | Board 2", "Duplicate keeps a copy right after it, shown: {:?}", copy.name);
        let copy = copy.id;
        assert!(state.apply_core(&ShellAction::EditWorkspaces(ListOp::Rename(copy, "Probing".into()))));
        assert_eq!(state.ui.workspaces.get(copy).map(|d| d.name.as_str()), Some("Probing"), "a workspace takes the name it is given");
        assert!(state.apply_core(&ShellAction::EditWorkspaces(ListOp::Delete(copy))));
        assert_eq!(state.ui.workspaces.current, id, "deleting the shown one shows the one before it, as in Blender");
        // the temporary layout: a copy shown over the row and edited, a second one in its place,
        // then Back: the row and its file as they were. Keep adds exactly one.
        let (row, file) = (state.ui.workspaces.list.clone(), state.ui.workspaces.to_ron());
        let temp = |note: &str, by| ShellAction::EditWorkspaces(ListOp::Temporary { from: id, note: note.into(), by });
        assert!(state.apply_core(&temp("Net VCC", ShownBy::Ai)));
        let shown = state.ui.workspaces.current;
        assert!(state.ui.workspaces.temp_shown() && state.ui.workspaces.current().name == "Net VCC", "the temporary layout shows, titled by its note");
        shell.sync_with(&mut cx, &mut state);
        let board = state.ui.workspaces.current().tree.showing(Editor::Board).expect("the copy shows the Board");
        assert!(state.apply_core(&ShellAction::EditAreas(WorkspaceOp::Close { area: board })));
        shell.sync_with(&mut cx, &mut state);
        assert!(!map(&cx, &shell).contains_key(&Editor::Board.tab()), "the temporary layout takes area ops as any workspace does");
        assert!(state.apply_core(&temp("Net GND", ShownBy::Ai)));
        let again = state.ui.workspaces.current();
        assert!(again.id == shown && again.name == "Net GND" && again.tree.showing(Editor::Board).is_some(), "a second one takes the first's place: its tab, a fresh copy");
        assert!(state.apply_core(&ShellAction::EditWorkspaces(ListOp::Dismiss)));
        shell.sync_with(&mut cx, &mut state);
        assert!(state.ui.workspaces.current == id && state.ui.workspaces.temp.is_none() && map(&cx, &shell).contains_key(&Editor::Board.tab()),
            "Back shows the workspace it came over, as it was");
        assert!(state.ui.workspaces.list == row && state.ui.workspaces.to_ron() == file, "the row and its file as they were");
        assert!(state.apply_core(&temp("", ShownBy::Person)) && state.apply_core(&ShellAction::EditWorkspaces(ListOp::Keep(None))));
        let kept = state.ui.workspaces.list.last().expect("a row");
        assert!(state.ui.workspaces.list.len() == row.len() + 1 && state.ui.workspaces.temp.is_none() && kept.id == state.ui.workspaces.current && kept.name == "Schematic | Board 2",
            "Keep adds exactly one, at the row's end, shown: {:?}", kept.name);
        // brought forward with no area holding it: Overrides joins Slicer's stack (lower stack closed), in front
        let front = |t: &AreaTree, e: Editor| t.showing(e).and_then(|a| t.instance(a)).map(|i| i.editor);
        let mut design = crate::workspaces::design_with_parts((false, None));
        let below = design.showing(Editor::Overrides).expect("multi-pane Design shows Overrides");
        design.apply(WorkspaceOp::Close { area: below }).expect("the lower stack closes");
        design.apply(WorkspaceOp::Reveal { editor: Editor::Overrides, from: None }).expect("Overrides shows");
        assert!(design.showing(Editor::Overrides) == design.showing(Editor::Slicer) && front(&design, Editor::Slicer) == Some(Editor::Overrides),
            "Overrides joins its nearest neighbour's stack, in front");
        // Parts, in no default: it joins the plates, as it stood before the default left it out
        let mut design = Origin::Design.tree().0;
        assert!(design.showing(Editor::Parts).is_none(), "Design's default holds no Parts");
        design.apply(WorkspaceOp::Reveal { editor: Editor::Parts, from: None }).expect("Parts shows");
        assert!(design.showing(Editor::Parts) == design.showing(Editor::Plates) && front(&design, Editor::Plates) == Some(Editor::Parts),
            "Parts joins the Plates stack, in front");
        let reveal_board = |tree: &mut AreaTree, above| {
            tree.apply(WorkspaceOp::Reveal { editor: Editor::Board, from: None }).expect("Board opens");
            let board = tree.showing(Editor::Board).expect("Board has its own area");
            let (split, axis, align, below) = tree.parent_split(board).expect("the new Board area has a parent split");
            assert!(axis == SplitterAxis::Vertical && matches!(align, SplitterAlign::Weighted(0.5)) && below
                && tree.parts(split) == Some((axis, above, board)), "Board must get the lower half of area {above:?}");
        };
        let mut sheet = Origin::Schematic.tree().0;
        let scope = sheet.showing(Editor::Scope).expect("Schematic has a Scope");
        let recorder = sheet.showing(Editor::Transport).expect("Schematic has a recorder");
        let recorder_split = |tree: &AreaTree| match tree.parent_split(recorder) {
            Some((split, SplitterAxis::Vertical, SplitterAlign::FromB(height), true)) => (split, height),
            other => panic!("the recorder must be pinned below its parent: {other:?}"),
        };
        let pinned = recorder_split(&sheet);
        reveal_board(&mut sheet, scope);
        assert!(sheet.showing(Editor::Transport) == Some(recorder) && recorder_split(&sheet) == pinned,
            "revealing Board must preserve the recorder's area, parent and pinned height");
        let mut design = Origin::Design.tree().0;
        let last = design.last_area();
        reveal_board(&mut design, last);
        let mut recorder_only = AreaTree::area(Editor::Transport).numbered();
        let last = recorder_only.last_area();
        reveal_board(&mut recorder_only, last);
        // no neighbour on screen: the area it was asked from; a view's never (the last area splits)
        let mut scan = Origin::Scan.tree().0;
        let panel = scan.showing(Editor::Scan).expect("Scan's panel");
        scan.apply(WorkspaceOp::Reveal { editor: Editor::Analysis, from: Some(panel) }).expect("Analysis shows");
        assert_eq!(scan.showing(Editor::Analysis), Some(panel), "a list joins the area it was asked from");
        let mut mech = Origin::Mechanics.tree().0;
        let plate = mech.showing(Editor::Viewport).expect("the plate");
        let areas = mech.areas().len();
        mech.apply(WorkspaceOp::Reveal { editor: Editor::Checks, from: Some(plate) }).expect("Checks shows");
        assert!(mech.areas().len() == areas + 1 && front(&mech, Editor::Viewport) == Some(Editor::Viewport), "a list never covers a view");
        let column = mech.showing(Editor::Checks).and_then(|a| mech.parent_split(a));
        assert!(matches!(column, Some((_, SplitterAxis::Horizontal, SplitterAlign::FromB(w), true)) if w == 320.0)
            && mech.parent_split(plate).map(|(split, ..)| split) == column.map(|(split, ..)| split),
            "a list asked from a view opens as a side column at its right, as wide as the side columns: {column:?}");
        // asked from nowhere, the same beside the workspace's first view (Electronics' sheet,
        // not the recorder under it, whose area is as tall as what it holds)
        let mut sheet = Origin::Schematic.tree().0;
        sheet.apply(WorkspaceOp::Reveal { editor: Editor::Checks, from: None }).expect("Checks shows");
        let circuit = sheet.showing(Editor::Circuit).expect("the sheet");
        assert!(sheet.parent_split(circuit).map(|(split, ..)| split) == sheet.showing(Editor::Checks).and_then(|a| sheet.parent_split(a)).map(|(split, ..)| split),
            "Checks opens beside the sheet");
        // Design without its lower stack (an old file's): no area shows Overrides; asked for from
        // the Slicer's area, it comes into the Slicer's stack, in front
        show_design_with_parts(&mut cx, &mut shell, &mut state);
        let below = tree(&shell).showing(Editor::Overrides).expect("multi-pane Design shows Overrides");
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditAreas(WorkspaceOp::Close { area: below })));
        shell.publish_screen(&mut cx, &mut state);
        assert!(!state.ui.on_screen(Editor::Overrides) && state.ui.on_screen(Editor::Slicer), "no area shows Overrides");
        let part = tree(&shell).showing(Editor::Slicer).expect("the Slicer's area");
        shell.pressed_area = shell.shown.map(|(ws, _)| (ws, part));
        act(&mut cx, &mut shell, &mut state, vec![Box::new(ShowPanel(Editor::Overrides)) as Box<dyn ActionTrait>]);
        shell.publish_screen(&mut cx, &mut state);
        assert!(tree(&shell).showing(Editor::Overrides) == Some(part) && front(&tree(&shell), Editor::Slicer) == Some(Editor::Overrides) && state.ui.on_screen(Editor::Overrides),
            "the press brings Overrides into the Slicer's stack, in front");

        // a Plate the dock holds but does not show is published hidden and lets go of the scene
        // host, which the Plate on screen takes with the shared studio work; it stays unparked
        let plate = Instance::first(Editor::Viewport);
        assert!(state.ui.plate_shown(plate), "Design shows its Plate");
        state.scene_gpu.borrow_mut().host = Some(PaneId::PLATE_ZERO);
        show(&mut cx, &mut shell, &mut state, Origin::Schematic);
        shell.publish_screen(&mut cx, &mut state);
        assert!(!state.ui.plate_shown(plate) && state.ui.plates_hidden == [plate.tab()], "the Schematic holds the Plate hidden: {:?}", state.ui.plates_hidden);
        assert!(state.scene_gpu.borrow().host.is_none() && !state.view.pane(PaneId::PLATE_ZERO).parked, "the hidden Plate lets go of the host and keeps its pane");
        // bound to a pane of its own, the stage's viewport, overlays, grab and gizmo name it
        let lease = state.lease_pane(PaneRole::Plate);
        let body = shell.view.dock(&cx, ids!(main.dock)).borrow_mut()
            .and_then(|mut dock| dock.items().get(&plate.tab()).map(|(_, body)| body.clone()))
            .expect("the hidden Plate's body stays resident");
        body.borrow_mut::<crate::ui::stage::FabStage>().expect("the Plate's body is a stage").bind(&mut cx, &mut state, lease.id(), plate);
        let named = [
            body.widget(&cx, ids!(viewport)).borrow::<crate::viewport::FabViewport>().map(|w| w.pane()),
            body.widget(&cx, ids!(design_overlay.tool_overlay)).borrow::<crate::tools::overlay::FabToolOverlay>().map(|w| w.pane),
            body.widget(&cx, ids!(design_overlay.part_gizmo)).borrow::<crate::tools::transform::FabPartGizmo>().map(|w| w.pane),
            body.widget(&cx, ids!(design_overlay.shape_handles)).borrow::<crate::tools::handles::FabShapeHandles>().map(|w| w.pane),
            body.widget(&cx, ids!(design_overlay.test_cube)).borrow::<crate::tools::test_cube::FabTestCube>().map(|w| w.pane),
            body.widget(&cx, ids!(design_overlay.force_editor)).borrow::<crate::tools::force_edit::FabForceEditor>().map(|w| w.pane),
            body.widget(&cx, ids!(mech_grab)).borrow::<crate::tools::mech_grab::FabMechGrab>().map(|w| w.pane),
            body.widget(&cx, ids!(nav_col.gizmo)).borrow::<crate::nav::gizmo::FabNavGizmo>().map(|w| w.pane),
        ];
        assert_eq!(named, [Some(lease.id()); 8], "every part of the bound stage draws and acts through its pane");
        body.borrow_mut::<crate::ui::stage::FabStage>().expect("the Plate's body is a stage").bind(&mut cx, &mut state, PaneId::PLATE_ZERO, plate);
        drop(lease);

        // Plate 2 beside Plate: bound before it draws to a pane of its own, at the lead's camera,
        // its rails folded; Plate, the lowest on screen, leads; the one pressed is active
        show(&mut cx, &mut shell, &mut state, Origin::Design);
        shell.publish_screen(&mut cx, &mut state);
        let area = tree(&shell).showing(Editor::Viewport).expect("Design shows its Plate");
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditAreas(WorkspaceOp::Split {
            area, side: Side::Right, editor: Editor::Viewport, align: SplitterAlign::Weighted(0.5),
        })));
        shell.publish_screen(&mut cx, &mut state);
        let second = Instance { editor: Editor::Viewport, n: 1 };
        let held = tree(&shell).instances().into_iter().find(|(_, i)| *i == second).map(|(area, _)| area).expect("the split opens Plate 2");
        let pane = state.view.plate_pane(1).expect("Plate 2 is bound to a pane");
        assert!(pane != PaneId::PLATE_ZERO && state.view.pane(pane).role == PaneRole::Plate, "Plate 2 leases a Plate pane: {pane:?}");
        assert_eq!(*state.view.camera(pane), *state.view.camera(PaneId::PLATE_ZERO), "Plate 2 opens at the lead's camera");
        assert_eq!(state.view.shown_plates, [PaneId::PLATE_ZERO, pane], "both Plates are on screen, Plate first");
        assert_eq!((state.view.lead_plate(), state.view.active_plate()), (PaneId::PLATE_ZERO, PaneId::PLATE_ZERO), "Plate leads and, unpressed, is active");
        assert!(!state.ui.workspaces.instance_state(second).tools, "Plate 2 opens with its rails folded");
        state.view.pressed_plate = pane;
        assert_eq!(state.view.active_plate(), pane, "the Plate pressed is the active one");
        // closed, no workspace holds Plate 2: its pane goes back, the lead is active again
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditAreas(WorkspaceOp::Close { area: held })));
        shell.publish_screen(&mut cx, &mut state);
        state.drain_released_panes();
        assert!(state.view.plate_pane(1).is_none() && state.view.panes[pane.0 as usize].is_none(), "Plate 2's pane goes back");
        assert_eq!((state.view.shown_plates.as_slice(), state.view.active_plate()), ([PaneId::PLATE_ZERO].as_slice(), PaneId::PLATE_ZERO),
            "the Plate left on screen leads and is active");

        // View › Underside view of Plate: a fresh Plate view beside it, Flipped to pane 0, its
        // rails folded; See through is kept with it; off and on again gives the same areas
        use crate::workspaces::PlatePair;
        let under = |cx: &mut Cx, shell: &mut FabShell, state: &mut AppState| {
            run(cx, shell, state, |cx, _, _| cx.action(ShellAction::EditWorkspaces(ListOp::Pair { source: 0, pair: PlatePair::Underside })));
            shell.publish_screen(cx, state);
            state.drain_released_panes();
        };
        let without = tree(&shell).numbered();
        under(&mut cx, &mut shell, &mut state);
        let with = tree(&shell).numbered();
        let (_, below) = state.ui.workspaces.paired(0, PlatePair::Underside).expect("the Underside view opens as a Plate view");
        let pane = state.view.plate_pane(below.n).expect("the Underside view is bound");
        assert_eq!(state.view.pane(pane).link, PaneLink::Linked { how: LinkHow::Flipped, to: PaneId::PLATE_ZERO }, "it looks up at Plate from below");
        assert!(!state.ui.workspaces.instance_state(below).tools, "the Underside view opens with its rails folded");
        assert!(state.apply_core(&ShellAction::SetPaneLink { pane, link: PaneLink::Linked { how: LinkHow::Through, to: PaneId::PLATE_ZERO } }));
        let kept = Workspaces::from_ron(&state.ui.workspaces.to_ron()).expect("the file reads back");
        assert_eq!(kept.instance_state(below).link, Some((LinkHow::Through, 0)), "See through is kept with the view, across a restart");
        under(&mut cx, &mut shell, &mut state);
        assert!(tree(&shell).numbered() == without && state.view.plate_pane(below.n).is_none(), "off closes it and lets its pane go");
        under(&mut cx, &mut shell, &mut state);
        assert!(tree(&shell).numbered() == with, "on, off, on gives the same areas");

        // the AI's temporary layout shows fresh Plate views: a camera move there leaves the
        // person's Plate and the file as they were, and Back lets them go
        let camera = *state.view.camera(PaneId::PLATE_ZERO);
        let file = state.ui.workspaces.to_ron();
        let from = state.ui.workspaces.current;
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditWorkspaces(ListOp::Temporary { from, note: "a look".into(), by: ShownBy::Ai })));
        shell.publish_screen(&mut cx, &mut state);
        let ai = state.view.active_plate();
        assert!(ai != PaneId::PLATE_ZERO && state.view.shown_plates.len() == 2, "the AI's Plate views are fresh ones: {:?}", state.view.shown_plates);
        state.view.camera_mut(ai).eye.x += 1.0;
        run(&mut cx, &mut shell, &mut state, |cx, _, _| cx.action(ShellAction::EditWorkspaces(ListOp::Dismiss)));
        shell.publish_screen(&mut cx, &mut state);
        state.drain_released_panes();
        assert_eq!(*state.view.camera(PaneId::PLATE_ZERO), camera, "the person's Plate keeps its camera");
        assert_eq!(state.ui.workspaces.to_ron(), file, "the settings file is as it was");
        assert!(state.view.panes[ai.0 as usize].is_none(), "Back lets the AI's Plate views go");
    }

    /// The area menu's edits: another Scope opens beside one, an editor on screen swaps places, a
    /// split shows the first editor not on screen, and the last area does not close.
    #[test]
    fn the_new_tab_button_adds_a_tab_brings_one_forward_or_moves_a_lone_editor() {
        use crate::ui::areas::OpError;
        let mut tree = layouts::defaults()[1].1.clone();
        let area_of = |t: &AreaTree, e: Editor| t.showing(e).expect("the editor has an area");
        let scope_area = area_of(&tree, Editor::Scope);
        let stack = |t: &AreaTree, a| t.stack_of(a).map(|(tabs, k)| (tabs.to_vec(), k)).expect("the area's stack");
        let (before, _) = stack(&tree, scope_area);
        // a repeatable editor the area shows: another instance, as a new tab in front
        tree.apply(WorkspaceOp::AddTab { area: scope_area, editor: Editor::Scope }).expect("a second Scope opens");
        let (tabs, k) = stack(&tree, scope_area);
        assert!(tabs.len() == before.len() + 1 && tabs[k].editor == Editor::Scope && tabs[k].tab() != Editor::Scope.tab(), "another Scope, in front: {tabs:?}");
        let before = tabs;
        // a lone editor another area holds moves here, as a new tab in front
        let board_area = area_of(&tree, Editor::Board);
        tree.apply(WorkspaceOp::AddTab { area: scope_area, editor: Editor::Board }).expect("the Board moves here");
        let (tabs, k) = stack(&tree, scope_area);
        assert!(tabs.len() == before.len() + 1 && tabs[k].editor == Editor::Board, "the Board is a new tab, in front: {tabs:?}");
        assert!(tree.area_of_tab(Editor::Board.tab()) != Some(board_area), "it left the area it was in");
        // one no area holds: a new tab of it, in front
        tree.apply(WorkspaceOp::AddTab { area: scope_area, editor: Editor::Analysis }).expect("Analysis opens here");
        let (tabs, k) = stack(&tree, scope_area);
        assert_eq!(tabs[k].editor, Editor::Analysis, "the new tab is in front");
        assert_eq!(tabs.last().map(|i| i.editor), Some(Editor::Analysis), "after the others");
        // one the area holds, behind: it comes forward, no tab added
        tree.apply(WorkspaceOp::AddTab { area: scope_area, editor: Editor::Board }).expect("the Board comes forward");
        let (again, k) = stack(&tree, scope_area);
        assert!(again.len() == tabs.len() && again[k].editor == Editor::Board, "brought forward, not added");
        assert_eq!(tree.apply(WorkspaceOp::AddTab { area: scope_area, editor: Editor::Board }).err(), Some(OpError::Unchanged), "already in front");
    }

    #[test]
    fn area_menu_edits_put_swap_split_and_close() {
        use crate::ui::areas::OpError;
        use crate::ui::popover::{ui_actions, FabUiAction};
        use crate::ui::workspace_tool;
        let defaults = layouts::defaults();
        let mut tree = defaults[1].1.clone();
        let area_of = |t: &AreaTree, e: Editor| t.showing(e).expect("the editor has an area");
        let scope_area = area_of(&tree, Editor::Scope);
        let circuit_area = area_of(&tree, Editor::Circuit);
        tree.apply(WorkspaceOp::SetEditor { area: circuit_area, editor: Editor::Scope }).expect("a second Scope opens");
        let second = tree.instance(circuit_area).expect("the Schematic's area");
        assert!(second.editor == Editor::Scope && second.tab() != Editor::Scope.tab(), "a Scope already shown opens another one");
        assert!(tree.showing(Editor::Circuit).is_none(), "the Schematic it replaced leaves the screen");
        let board_area = area_of(&tree, Editor::Board);
        tree.apply(WorkspaceOp::SetEditor { area: circuit_area, editor: Editor::Board }).expect("the Board swaps in");
        assert_eq!(tree.area_of_tab(second.tab()), Some(board_area), "an editor on screen swaps places with the one asked");
        let editor = layouts::next_editor(&tree);
        assert_eq!(editor, layouts::ELEC_3D, "a split shows the first editor not on screen, the 3D view");
        tree.apply(WorkspaceOp::Split { area: scope_area, side: Side::Right, editor, align: SplitterAlign::Weighted(0.5) }).expect("the Scope's area splits");
        let new = area_of(&tree, layouts::ELEC_3D);
        tree.apply(WorkspaceOp::Close { area: new }).expect("the new area closes");
        assert_eq!(tree.area_of_tab(Editor::Scope.tab()), Some(scope_area), "the area beside takes the room back");
        let mut one = defaults[1].1.clone();
        for editor in [Editor::Board, Editor::Scope] {
            let area = area_of(&one, editor);
            one.apply(WorkspaceOp::Close { area }).expect("areas close down to one");
        }
        let last = area_of(&one, Editor::Circuit);
        assert_eq!(one.apply(WorkspaceOp::Close { area: last }).err(), Some(OpError::LastArea), "the last area does not close");

        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show(&mut cx, &mut shell, &mut state, Origin::Mechanics);
        let plate = Instance::first(Editor::Viewport);
        let plate_area = area_of(&state.ui.workspaces.current().tree, plate.editor).0;
        // The area menu offers editor switching only (no Tools, Swap, Split, Maximize, or Close entries).
        let open = cx.capture_actions(|cx| shell.open_area_menu(cx, plate.editor.tab(), Rect::default(), Some(&state)));
        let rows = ui_actions(&open).find_map(|a| match a {
            FabUiAction::OpenMenu { owner, items, .. } if *owner == AREA_MENU => Some(items),
            _ => None,
        }).expect("the nub opens the area's menu");
        for removed in ["Tools", "Close tab", "Close area", "Swap with", "Split down", "Split right", "Maximize", "Restore", "Area"] {
            assert!(!rows.iter().any(|row| row.label == removed), "area menu must omit '{removed}'");
        }
        assert!(rows.iter().any(|row| row.label == "Design"), "3D views lists Design");
        assert!(rows.iter().any(|row| row.label == "Print" && row.current), "Print is marked current in Mechanics mode");
        assert!(rows.iter().any(|row| row.label == "Analysis"), "3D views lists Analysis");
        assert!(rows.iter().any(|row| row.label == "Product"), "3D views lists Product");
        assert!(!rows.iter().any(|row| row.label == "3D"), "generic 3D entry replaced by Design/Print/Analysis/Product");

        let mut probe = state.ui.workspaces.clone();
        // The 3D editor's tool rail cannot be hidden via View options or workspace_tool.
        let vp = shell.view.dock(&cx, ids!(main.dock)).item(plate.tab());
        assert!(vp.widget(&cx, ids!(view_flyout.options_card.sec_display.body.display_grid.o_rails)).is_empty(),
            "View options omits the Tool rails toggle");
        assert!(vp.view(&cx, ids!(model_ui.left)).visible(), "3D tool rail stays visible");

        let mut mode = state.ui.plate_mode;
        let edit = |ws: &mut Workspaces, mode: &mut PlateMode, text: String| workspace_tool::run(&text, ws, mode, &|_| true);
        let error = edit(&mut probe, &mut mode, format!("region({plate_area}, tools: off)")).expect_err("the 3D tool rail cannot be folded");
        assert!(error.contains("3D has no foldable tool shelf"), "{error}");
        let design_ws = of_origin(&state, Origin::Design);
        let plates_area = area_of(&probe.get(design_ws).unwrap().tree, Editor::Plates).0;
        let error = edit(&mut probe, &mut mode, format!("switch(\"3D modeling\") region({plates_area}, tools: off)")).expect_err("the Project browser panel has no shelf");
        assert!(error.contains("Project browser has no foldable tool shelf") && error.contains("Schematic"), "{error}");
        let schematic = of_origin(&state, Origin::Schematic);
        let sheet_area = area_of(&probe.get(schematic).unwrap().tree, Editor::Circuit).0;
        edit(&mut probe, &mut mode, format!("switch(\"Schematic\") region({sheet_area}, side: left) region({sheet_area}, tools: off)"))
            .expect("the Library can move and fold independently");
        let read = workspace_tool::describe(&probe, mode, &[], false, &|_| true);
        assert!(read.contains("front: \"Schematic\" tools: off side: left"), "folding keeps the Library on the chosen side: {read}");
    }

    #[test]
    fn every_workspace_shows_its_view_and_each_panel_once() {
        for ws in Workspace::ALL {
            let (tree, _) = Origin::of_kind(ws).tree();
            // Design opens with 3D view + Project browser (no Code split); toggling Code splits it beside 3D.
            let mut with_code = tree.clone();
            let has_with_code = if ws == Workspace::Design {
                let vp = with_code.showing(Editor::Viewport).expect("Design has Viewport");
                with_code.apply(WorkspaceOp::Split {
                    area: vp,
                    side: Side::Right,
                    editor: Editor::Code,
                    align: SplitterAlign::FromB(crate::workspaces::CODE_START_W),
                }).expect("the Program's tab opens");
                true
            } else {
                false
            };
            for (tree, code) in [(tree.clone(), false), (with_code, has_with_code)] {
            for narrow in [None, Some(900.0)] {
            let layout = present(&tree, &Present { narrow, ..Present::default() });
            let view = match ws {
                Workspace::Arm => Editor::ArmCell,
                Workspace::Scan => Editor::ScanView,
                Workspace::Electronics => Editor::Circuit,
                Workspace::Design | Workspace::Mechanics | Workspace::Monitor => Editor::Viewport,
            };
            assert!(layout.contains_key(&view.tab()), "{ws:?} includes its {view:?} view");
            let mut seen = Vec::new();
            for item in layout.values() {
                if let DockItem::Tabs { tabs, .. } = item {
                    for t in tabs {
                        assert!(!seen.contains(t), "{ws:?} lists each panel in only one tab set");
                        seen.push(*t);
                        assert!(layout.contains_key(t), "{ws:?} has a panel for each tab");
                    }
                }
            }
            assert!(layout.contains_key(&live_id!(root)), "{ws:?} has a dock root");
            if ws == Workspace::Electronics {
                assert_eq!(panels_in(&layout), vec![Editor::Circuit, Editor::Scope, Editor::Transport],
                    "Electronics starts on its first workspace: the Schematic over the Scope, over the recorder");
                assert!(matches!(layout.get(&live_id!(root)), Some(DockItem::Splitter { axis: SplitterAxis::Vertical, align: SplitterAlign::FromB(_), a, b })
                    if *a == AreaId(1).split_live_id() && layout.get(b).is_some_and(|i| matches!(i, DockItem::Tabs { tabs, hide_tab_bar: true, .. } if *tabs == [Editor::Transport.tab()]))),
                    "the recorder's area is pinned under the others, its tab bar hidden (its notch is its menu)");
                assert!(matches!(layout.get(&AreaId(1).split_live_id()), Some(DockItem::Splitter { axis: SplitterAxis::Vertical, align: SplitterAlign::Weighted(w), a, b })
                    if (*w - 0.64).abs() < 1e-9 && layout.get(a).is_some_and(|i| matches!(i, DockItem::Tabs { tabs, hide_tab_bar: true, .. } if *tabs == [Editor::Circuit.tab()]))
                        && layout.get(b).is_some_and(|i| matches!(i, DockItem::Tabs { tabs, hide_tab_bar: true, .. } if *tabs == [Editor::Scope.tab()]))),
                    "the first workspace's areas are the Schematic over the Scope, 64 to 36, each with no tab row (its notch is its menu)");
            }
            assert_eq!(layout.contains_key(&Editor::Code.tab()), code, "{ws:?}: the code split follows its toggle");
            }
            }
        }
    }

    #[test]
    fn dock_tab_close_button_closes_specific_tab_and_drops_closeable_on_last_tab() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show_design_with_parts(&mut cx, &mut shell, &mut state);

        // Start from a known 2-area tree: [Plates, Parts] (Plates front) beside [Viewport].
        let ws_id = state.ui.workspaces.current;
        if let Some(def) = state.ui.workspaces.list.iter_mut().find(|d| d.id == ws_id) {
            def.tree = AreaTree::beside(
                AreaTree::stack(&[Editor::Plates, Editor::Parts], 0),
                AreaTree::area(Editor::Viewport),
                0.3,
            ).numbered();
            def.shape += 1;
        }
        shell.sync_with(&mut cx, &mut state);

        let template_of = |shell: &FabShell, tab: LiveId| match shell.layout.get(&tab) {
            Some(DockItem::Tab { template, .. }) => Some(*template),
            _ => None,
        };
        assert_eq!(template_of(&shell, Editor::Plates.tab()), Some(live_id!(CloseableTab)));
        assert_eq!(template_of(&shell, Editor::Parts.tab()), Some(live_id!(CloseableTab)));
        assert_eq!(template_of(&shell, Editor::Viewport.tab()), Some(live_id!(CloseableTab)));

        let dock_uid = shell.view.dock(&cx, ids!(main.dock)).widget_uid();
        let close_tab = |cx: &mut Cx, shell: &mut FabShell, state: &mut AppState, tab: LiveId| {
            let actions = cx.capture_actions(|cx| cx.widget_action(dock_uid, DockAction::TabCloseWasPressed(tab)));
            act(cx, shell, state, actions);
        };

        // Closing the background tab (Parts) closes Parts and keeps Plates active.
        close_tab(&mut cx, &mut shell, &mut state, Editor::Parts.tab());
        assert_eq!(template_of(&shell, Editor::Parts.tab()), None, "Parts closed from its tab button");
        assert_eq!(template_of(&shell, Editor::Plates.tab()), Some(live_id!(CloseableTab)), "Plates remains and stays closable");
        assert_eq!(template_of(&shell, Editor::Viewport.tab()), Some(live_id!(CloseableTab)));

        // Closing Plates removes its area and leaves Viewport alone as a non-closable PermanentTab.
        close_tab(&mut cx, &mut shell, &mut state, Editor::Plates.tab());
        assert_eq!(template_of(&shell, Editor::Plates.tab()), None);
        assert_eq!(template_of(&shell, Editor::Viewport.tab()), Some(live_id!(PermanentTab)), "last remaining tab drops close button");

        // Closing the lone remaining tab is ignored cleanly.
        close_tab(&mut cx, &mut shell, &mut state, Editor::Viewport.tab());
        assert_eq!(template_of(&shell, Editor::Viewport.tab()), Some(live_id!(PermanentTab)));
    }

    #[test]
    fn parts_and_part_sidebars_offer_in_default_design_and_fall_back_together() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show(&mut cx, &mut shell, &mut state, Origin::Design);
        assert!(Editor::Parts.retired(), "Parts is retired as a standalone dock editor");
        assert!(crate::ui::editors::MENU.iter().all(|(_, list)| !list.contains(&Editor::Parts)),
            "Parts is not offered in the dock editor menu");
        assert!(state.ui.parts_sidebar, "Parts sidebar is open by default");

        let saved = state.ui.workspaces.to_ron();
        // Wide default Design: both Parts and Part are offered as 3D view sidebars (no dock tabs).
        shell.width = 1920.0;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(state.ui.parts_side_offered, "Parts sidebar offered on wide default Design");
        assert!(state.ui.part_side_offered, "Part sidebar offered on wide default Design");
        assert!(!shell.layout.contains_key(&Editor::Parts.tab()), "no Parts dock tab when sidebar is offered");
        assert!(!shell.layout.contains_key(&Editor::Part.tab()), "no Part dock tab when sidebar is offered");
        check_dock(&mut cx, &shell);

        // Revealing Parts while sidebar is offered expands the sidebar instead of adding a dock tab.
        let actions = cx.capture_actions(|cx| shell.show_panel(cx, Editor::Parts));
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<StageAction>(), Some(StageAction::PartsSidebar(true)))));

        // Narrow window: both Parts and Part fall back to transient dock tabs in Plates' stack.
        shell.width = 560.0;
        shell.narrow = true;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(!state.ui.parts_side_offered);
        assert!(!state.ui.part_side_offered);
        let set = shell.set_of_tab(Editor::Plates.tab()).expect("Plates has a tab set");
        assert!(matches!(&shell.layout[&set], DockItem::Tabs { tabs, .. }
            if tabs == &[Editor::Plates.tab(), Editor::Parts.tab(), Editor::Part.tab()]));
        // Transient Parts tab cannot be dragged out.
        shell.drag_tab(Editor::Parts.tab());
        assert!(shell.drag.is_none());
        check_dock(&mut cx, &shell);

        // Pressing the transient Parts tab and widening back re-expands the Parts sidebar.
        state.ui.parts_sidebar = false;
        shell.view.dock(&mut cx, ids!(main.dock)).select_tab(&mut cx, Editor::Parts.tab());
        shell.tab_pressed(&mut cx, Editor::Parts.tab(), Some(&state));
        shell.width = 1920.0;
        shell.narrow = false;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(state.ui.parts_side_offered && state.ui.part_side_offered);
        assert!(state.ui.parts_sidebar, "widening from active transient Parts tab opens the Parts sidebar");
        assert!(!shell.layout.contains_key(&Editor::Parts.tab()));
        assert!(!shell.layout.contains_key(&Editor::Part.tab()));
        check_dock(&mut cx, &shell);

        // Test prints taking the right side sends both back to transient tabs, then restores both.
        state.print.test_mode = true;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(!state.ui.parts_side_offered && !state.ui.part_side_offered);
        assert!(shell.layout.contains_key(&Editor::Parts.tab()) && shell.layout.contains_key(&Editor::Part.tab()));
        check_dock(&mut cx, &shell);

        state.print.test_mode = false;
        shell.sync_part_placement(&mut cx, &mut state);
        assert!(state.ui.parts_side_offered && state.ui.part_side_offered);
        assert!(!shell.layout.contains_key(&Editor::Parts.tab()) && !shell.layout.contains_key(&Editor::Part.tab()));
        check_dock(&mut cx, &shell);
        assert_eq!(state.ui.workspaces.to_ron(), saved, "transient placement never mutates saved workspaces");
    }

    #[test]
    fn opening_project_browser_tab_keeps_parts_and_part_out_of_tab_bar() {
        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show(&mut cx, &mut shell, &mut state, Origin::Design);
        let mut def = state.ui.workspaces.current().clone();
        def.tree = AreaTree::area(Editor::Viewport).numbered();
        let area = def.tree.id();
        shell.width = 1440.0;
        shell.narrow = false;
        shell.update_part_placement(&mut state, Some(&def));
        shell.show_workspace(&mut cx, &def);
        assert!(state.ui.parts_side_offered && state.ui.part_side_offered);
        assert!(!shell.layout.contains_key(&Editor::Parts.tab()));
        assert!(!shell.layout.contains_key(&Editor::Part.tab()));
        check_dock(&mut cx, &shell);

        // Opening Project browser via the + menu in the 3D area puts it in front of 3D.
        assert!(def.tree.apply(WorkspaceOp::AddTab { area, editor: Editor::Plates }).is_ok());
        shell.update_part_placement(&mut state, Some(&def));
        shell.show_workspace(&mut cx, &def);
        assert!(!shell.layout.contains_key(&Editor::Parts.tab()),
            "opening Project browser must not move Parts into a dock tab");
        assert!(!shell.layout.contains_key(&Editor::Part.tab()),
            "opening Project browser must not move Part into a dock tab");
        let set = shell.set_of_tab(Editor::Plates.tab()).expect("Plates is in the tab bar");
        assert!(matches!(&shell.layout[&set], DockItem::Tabs { tabs, selected, .. }
            if tabs == &[Editor::Viewport.tab(), Editor::Plates.tab()] && *selected == 1));
        check_dock(&mut cx, &shell);
    }

    #[test]
    fn dock_focus_tracks_tabs_and_cmd_f_opens_toolbar_search() {
        let (mut cx, mut shell, mut state, errors) = electronics_shell();
        assert!(errors.is_empty(), "shell startup errors: {errors:?}");
        show(&mut cx, &mut shell, &mut state, Origin::Design);

        let cmd_f = Event::KeyDown(KeyEvent {
            key_code: KeyCode::KeyF,
            is_repeat: false,
            modifiers: KeyModifiers {
                logo: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            },
            time: 0.1,
        });
        let type_ev = |s: &str| Event::TextInput(TextInputEvent {
            input: s.to_owned(),
            replace_last: false,
            was_paste: false,
            composition: None,
            full_state_sync: None,
            replace_range: None,
        });

        // Selecting a searchable tab (`Plates`) gives it dock focus, bare typing does NOT steal keys,
        // and Cmd/Ctrl+F opens & focuses its toolbar search input.
        shell.show_panel(&mut cx, Editor::Plates);
        assert_eq!(shell.focused_tab(), Some((Editor::Plates.tab(), Editor::Plates)));
        assert!(shell.has_focused_search(&cx), "focused Plates tab has a toolbar search");
        shell.handle_event(&mut cx, &type_ev("b"), &mut Scope::with_data(&mut state));
        let plates_body = shell.view.dock(&cx, ids!(main.dock)).item(Editor::Plates.tab());
        let search_input = plates_body.text_input(&cx, ids!(tools.search.row.input));
        assert_eq!(search_input.text(), "", "bare typing must not automatically trigger tab search");
        shell.handle_event(&mut cx, &cmd_f, &mut Scope::with_data(&mut state));
        assert!(search_input.visible(), "Cmd/Ctrl+F opens Plates toolbar search");

        // Moving dock focus to the 3D Viewport has no tab search target.
        shell.show_panel(&mut cx, Editor::Viewport);
        assert_eq!(shell.focused_tab(), Some((Editor::Viewport.tab(), Editor::Viewport)));
        assert!(!shell.focused_part_sidebar());
        assert!(!shell.has_focused_search(&cx), "3D canvas focus has no toolbar search target");

        // Switching to Slicer: Cmd/Ctrl+F opens Slicer's search.
        run(&mut cx, &mut shell, &mut state, |cx, shell, _| shell.show_panel(cx, Editor::Slicer));
        assert_eq!(shell.focused_tab(), Some((Editor::Slicer.tab(), Editor::Slicer)));
        assert!(shell.has_focused_search(&cx));
        shell.handle_event(&mut cx, &cmd_f, &mut Scope::with_data(&mut state));
        let slicer_body = shell.view.dock(&cx, ids!(main.dock)).item(Editor::Slicer.tab());
        assert!(slicer_body.text_input(&cx, ids!(bar.search.row.input)).visible(), "Cmd/Ctrl+F opens Slicer search");

        // Switching to Plates (Project browser): Cmd/Ctrl+F opens its search.
        run(&mut cx, &mut shell, &mut state, |cx, shell, _| shell.show_panel(cx, Editor::Plates));
        assert_eq!(shell.focused_tab(), Some((Editor::Plates.tab(), Editor::Plates)));
        assert!(shell.has_focused_search(&cx));
        assert!(shell.open_focused_search(&mut cx), "Plates search opens via Cmd/Ctrl+F");

        // Switching to Library in Schematic: Cmd/Ctrl+F focuses LibraryPanel's search input.
        show(&mut cx, &mut shell, &mut state, Origin::Schematic);
        run(&mut cx, &mut shell, &mut state, |cx, shell, _| shell.show_panel(cx, Editor::Library));
        assert_eq!(shell.focused_tab(), Some((Editor::Library.tab(), Editor::Library)));
        assert!(shell.has_focused_search(&cx));
        assert!(shell.open_focused_search(&mut cx), "Library search opens via Cmd/Ctrl+F");
    }

    #[test]
    fn dock_focus_in_design_part_sidebar_uses_cmd_f_and_ignores_view_flyout() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.ui.parts_sidebar = true;
            s.ui.part_sidebar = true;
        }
        test.draw_sized(dvec2(1920.0, 900.0));
        // Second draw settles floating part_side visibility and layout rects.
        test.draw_sized(dvec2(1920.0, 900.0));

        let card_rect = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            assert!(vp.view(&test.cx, ids!(model_ui.part_side)).visible(), "Parts sidebar visible in wide Design");
            vp.view(&test.cx, ids!(model_ui.part_side.part_room.part_card)).area().rect(&test.cx)
        };
        assert!(card_rect.size.x > 10.0 && card_rect.size.y > 10.0, "part_card has valid drawn rect: {card_rect:?}");

        // Clicking inside the floating part_card sets dock focus on the sidebar.
        let click = Event::MouseDown(MouseDownEvent {
            abs: card_rect.pos + dvec2(12.0, 12.0),
            button: MouseButton::PRIMARY,
            window_id: test.window.window_id(),
            modifiers: Default::default(),
            time: 0.1,
            handled: Default::default(),
        });
        test.root.handle_event(&mut test.cx, &click, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.focused_part_sidebar(), "clicking inside part_card focuses the sidebar");
            assert!(shell.has_focused_search(&test.cx), "focused Parts sidebar has search target");
        }

        // Bare typing does not steal keys; Cmd/Ctrl+F opens the sidebar filter input.
        let typed = Event::TextInput(TextInputEvent {
            input: "gear".to_owned(),
            replace_last: false,
            was_paste: false,
            composition: None,
            full_state_sync: None,
            replace_range: None,
        });
        test.root.handle_event(&mut test.cx, &typed, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            let input = vp.text_input(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar.side_search_parts.row.input));
            assert_eq!(input.text(), "", "bare typing does not auto-populate sidebar filter");
        }
        let cmd_f = Event::KeyDown(KeyEvent {
            key_code: KeyCode::KeyF,
            is_repeat: false,
            modifiers: KeyModifiers {
                logo: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            },
            time: 0.15,
        });
        test.root.handle_event(&mut test.cx, &cmd_f, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            let input = vp.text_input(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar.side_search_parts.row.input));
            assert!(input.visible(), "Cmd/Ctrl+F opens the focused sidebar search input");
        }

        // Opening View options over part_card: clicking inside options_card must NOT focus part_card.
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            vp.borrow_mut::<crate::ui::stage::FabStage>().unwrap().set_options_open(true);
        }
        test.draw_sized(dvec2(1920.0, 900.0));
        let flyout_rect = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            assert!(vp.view(&test.cx, ids!(view_flyout)).visible(), "View options flyout open");
            vp.view(&test.cx, ids!(view_flyout.options_card)).area().rect(&test.cx)
        };
        let flyout_click = Event::MouseDown(MouseDownEvent {
            abs: flyout_rect.pos + dvec2(20.0, 20.0),
            button: MouseButton::PRIMARY,
            window_id: test.window.window_id(),
            modifiers: Default::default(),
            time: 0.18,
            handled: Default::default(),
        });
        test.root.handle_event(&mut test.cx, &flyout_click, &mut Scope::with_data(&mut *test.state.borrow_mut()));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(!shell.focused_part_sidebar(), "clicking inside open View options flyout must not focus underlying part_card");
        }

        // Tab bar right edge renders the Maximize button when multiple areas are visible, and clicking it maximizes.
        let (max_rect, is_restore) = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let nubs = shell.view.widget(&test.cx, ids!(area_nubs));
            let res = nubs.borrow::<crate::ui::area_notch::FabAreaNotches>()
                .unwrap()
                .max_button_rect(&test.cx, Editor::Viewport.tab())
                .expect("Maximize icon button shown on multi-area tab bar");
            res
        };
        assert!(!is_restore, "unmaximized area shows Maximize icon");
        let vp_rect = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab()).area().rect(&test.cx)
        };
        assert!(
            max_rect.pos.x + max_rect.size.x <= vp_rect.pos.x + vp_rect.size.x + 0.5
                && max_rect.pos.x >= vp_rect.pos.x + vp_rect.size.x - 32.0
                && max_rect.pos.y < vp_rect.pos.y,
            "Maximize button sits at right end of the tab bar: max={max_rect:?} vp={vp_rect:?}"
        );
    }

    #[test]
    fn button_groups_keep_uniform_padding_and_aligned_items() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            s.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
            s.apply_core(&ShellAction::SetModeling(false));
        }
        test.draw_sized(dvec2(1920.0, 900.0));
        test.draw_sized(dvec2(1920.0, 900.0));

        let vp = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab())
        };
        let mg = vp.view(&test.cx, ids!(render_row.modes_row.mode_group));
        assert!(mg.visible(), "mode_group is visible in 3D toolbar");
        let main_group = mg.view(&test.cx, ids!(main));
        let sub = mg.view(&test.cx, ids!(sub_print));
        assert!(main_group.visible(), "main mode button group is visible");
        assert!(sub.visible(), "Print sub-button-group appears beside main mode group in Print workflow");
        let group = main_group.area().rect(&test.cx);
        let sub_rect = sub.area().rect(&test.cx);
        let design = main_group.radio_button(&test.cx, ids!(m_design)).area().rect(&test.cx);
        let prod = main_group.radio_button(&test.cx, ids!(m_product)).area().rect(&test.cx);
        let plate = sub.radio_button(&test.cx, ids!(pm_plate)).area().rect(&test.cx);
        let tests = sub.radio_button(&test.cx, ids!(pm_tests)).area().rect(&test.cx);
        let mech = sub.radio_button(&test.cx, ids!(pm_mechanics)).area().rect(&test.cx);

        assert!((group.size.y - 24.0).abs() < 0.5, "main mode group total height matches 24pt toolbar controls: {group:?}");
        assert!((sub_rect.size.y - 24.0).abs() < 0.5, "separate sub-mode group matches 24pt toolbar height: {sub_rect:?}");
        assert!((sub_rect.pos.y - group.pos.y).abs() < 0.5, "sub-mode group aligns vertically with main mode group: main={group:?} sub={sub_rect:?}");
        assert!(sub_rect.pos.x >= group.pos.x + group.size.x + 5.0, "sub-mode group sits cleanly to the right of main mode group: main={group:?} sub={sub_rect:?}");
        assert!((design.pos.x - group.pos.x - 2.0).abs() < 0.5, "outer left padding should be 2pt (group={group:?}, design={design:?})");
        assert!(((group.pos.x + group.size.x) - (prod.pos.x + prod.size.x) - 2.0).abs() < 0.5, "outer right padding should be 2pt (group={group:?}, prod={prod:?})");
        for (name, r) in [("Plate", plate), ("Test prints", tests), ("Mechanics", mech)] {
            assert!((r.size.y - 20.0).abs() < 0.5, "{name} sub-item height should be 20pt: {r:?}");
            assert!((r.pos.y - sub_rect.pos.y - 2.0).abs() < 0.5, "{name} sub top padding should be 2pt (sub={sub_rect:?}, item={r:?})");
            assert!(((sub_rect.pos.y + sub_rect.size.y) - (r.pos.y + r.size.y) - 2.0).abs() < 0.5,
                "{name} sub bottom padding should be 2pt (sub={sub_rect:?}, item={r:?})");
        }
        let sub_left_pad = plate.pos.x - sub_rect.pos.x;
        let sub_right_pad = (sub_rect.pos.x + sub_rect.size.x) - (mech.pos.x + mech.size.x);
        assert!((sub_left_pad - 2.0).abs() < 0.5, "sub-group left padding should be 2pt, got {sub_left_pad}");
        assert!((sub_right_pad - 2.0).abs() < 0.5, "sub-group right padding should be 2pt, got {sub_right_pad}");
        let mech_gap = mech.pos.x - (tests.pos.x + tests.size.x);
        assert!((mech_gap - 1.0).abs() < 0.5, "Mechanics spacing should match sibling 1pt gap, got {mech_gap}");

        // Standalone Product editor is retired in favor of the 3D editor's Product mode.
        assert!(Editor::Device.retired(), "Editor::Device is retired");
        assert!(crate::ui::editors::MENU.iter().all(|(_, list)| !list.contains(&Editor::Device)),
            "area menu offers only the unified 3D editor, not a separate Product editor");

        // Force panel wrapped button group fits its items cleanly with symmetric 2pt padding.
        let mut force_test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabForcePanel{} });
            WidgetRef::script_from_value(vm, value)
        });
        force_test.draw_sized(dvec2(520.0, 400.0));
        let fields = force_test.root.view(&force_test.cx, ids!(body.fields));
        let fg = fields.area().rect(&force_test.cx);
        let first = fields.radio_button(&force_test.cx, ids!(f_vm)).area().rect(&force_test.cx);
        let last = fields.radio_button(&force_test.cx, ids!(f_u)).area().rect(&force_test.cx);
        assert!((first.pos.x - fg.pos.x - 2.0).abs() < 0.5, "Force group left pad = 2pt (fg={fg:?}, first={first:?})");
        assert!(((fg.pos.x + fg.size.x) - (last.pos.x + last.size.x) - 2.0).abs() < 0.5,
            "Force group right pad = 2pt without trailing empty fill (fg={fg:?}, last={last:?})");
        assert!((first.pos.y - fg.pos.y - 2.0).abs() < 0.5, "Force group top pad = 2pt");
        assert!(((fg.pos.y + fg.size.y) - (first.pos.y + first.size.y) - 2.0).abs() < 0.5, "Force group bottom pad = 2pt");
    }

    #[test]
    fn ai_chat_floats_over_the_3d_view_unfolds_and_folds() {
        use crate::ui::ai_panel::FabAiFloat;

        assert!(Editor::Ai.retired(), "the chat is no dock editor");
        assert!(crate::ui::editors::MENU.iter().all(|(_, list)| !list.contains(&Editor::Ai)));

        let size = dvec2(1600.0, 900.0);
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().ui.enter(Workspace::Design);
        test.draw_sized(size);
        test.draw_sized(size);

        let card = |test: &PartTest| {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let float = shell.view.widget(&test.cx, ids!(ai_float));
            let rect = float.borrow::<FabAiFloat>().unwrap().card_rect();
            rect.expect("the chat shows")
        };
        let view = |test: &PartTest| {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab()).area().rect(&test.cx)
        };
        // The `ShowAi`s of an event, and of the actions it gives.
        let send = |test: &mut PartTest, ev: Event| {
            let mut got = Vec::new();
            let mut ev = ev;
            for _ in 0..3 {
                let acts = test.cx.capture_actions(|cx| {
                    let mut s = test.state.borrow_mut();
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *s));
                });
                if acts.is_empty() {
                    break;
                }
                got.extend(shell_actions(&acts).filter_map(|a| if let ShellAction::ShowAi(on) = a { Some(*on) } else { None }));
                ev = Event::Actions(acts);
            }
            got
        };
        let down = |abs: DVec2, time: f64| Event::MouseDown(MouseDownEvent {
            abs, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time,
        });
        let up = |abs: DVec2, time: f64| Event::MouseUp(MouseUpEvent {
            abs, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time,
        });
        // Its rects frame by frame until it rests.
        let run = |test: &mut PartTest, from: f64| {
            let mut rects = Vec::new();
            for step in 0..60 {
                test.step_next_frame(from + step as f64 / 60.0);
                test.draw_incremental(size);
                rects.push(card(test));
            }
            rects
        };

        // Folded: a pill at the foot of the 3D view, centred.
        let (pill, vp) = (card(&test), view(&test));
        assert!(pill.size.y < 48.0 && pill.size.x < 400.0, "{pill:?}");
        assert!((pill.center().x - vp.center().x).abs() < 1.0, "{pill:?} in {vp:?}");
        let foot = pill.pos.y + pill.size.y;
        assert!(foot <= vp.pos.y + vp.size.y && foot > vp.pos.y + vp.size.y - 60.0, "{pill:?} in {vp:?}");
        let chat_uid = test.root.borrow::<FabShell>().unwrap().ai_panel(&mut test.cx).expect("resident while folded").widget_uid();

        // The composer's attach and send buttons stand on it, at its ends.
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let chat = shell.ai_panel(&mut test.cx).unwrap();
            let at = |id| chat.widget(&test.cx, id).area().rect(&test.cx);
            let (attach, send) = (at(ids!(attach_button)), at(ids!(send_button)));
            for tool in [attach, send] {
                assert!(tool.size.x > 0.0 && pill.contains(tool.pos) && pill.contains(tool.pos + tool.size), "{tool:?} in {pill:?}");
            }
            assert!(attach.center().x < pill.pos.x + 40.0 && send.center().x > pill.pos.x + pill.size.x - 40.0, "{attach:?} {send:?}");
        }

        // A press on it unfolds it, smoothly and off its foot.
        let mut got = send(&mut test, down(pill.center(), 1.0));
        got.extend(send(&mut test, up(pill.center(), 1.05)));
        assert!(got.contains(&true) && !got.contains(&false), "{got:?}");
        test.state.borrow_mut().apply_core(&ShellAction::ShowAi(true));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(size);
        let rects = run(&mut test, 2.0);
        let open = *rects.last().unwrap();
        assert!(open.size.y > 200.0 && open.size.x > 400.0, "{open:?}");
        let between = rects.iter().filter(|r| r.size.y > pill.size.y + 5.0 && r.size.y < open.size.y - 5.0).count();
        assert!(between >= 6, "over many frames: {rects:?}");
        assert!(rects.iter().all(|r| (r.pos.y + r.size.y - foot).abs() < 0.5), "stands on its foot: {rects:?}");
        assert_eq!(view(&test), vp, "the 3D view keeps its room");
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let panel = shell.view.widget(&test.cx, ids!(ai_float.panel));
            for part in [ids!(editor_bar.model_btn), ids!(editor_bar.follow_ai), ids!(editor_bar.new_chat), ids!(editor_bar.fold)] {
                let rect = panel.widget(&test.cx, part).area().rect(&test.cx);
                assert!(rect.size.x > 0.0 && open.contains(rect.center()), "{part:?} at {rect:?}");
            }
            let chat = shell.ai_panel(&mut test.cx).unwrap();
            assert_eq!(chat.widget_uid(), chat_uid, "the same conversation");
            let input = chat.widget(&test.cx, ids!(input)).area();
            assert!(open.contains(input.rect(&test.cx).center()));
        }

        // Neither a press on its edge (from just outside it too) nor on its bar folds it.
        for (at, time) in [(dvec2(open.pos.x + open.size.x + 2.0, open.center().y), 3.0), (dvec2(open.center().x, open.pos.y + 8.0), 3.5)] {
            let mut got = send(&mut test, down(at, time));
            got.extend(send(&mut test, up(at, time + 0.05)));
            assert!(got.is_empty(), "{got:?}");
        }
        assert_eq!(test.state.borrow().ui.ai_card, Default::default(), "a press alone moves nothing");
        // Dragged, it stands where the person put it, and folds to there.
        let shift = dvec2(-30.0, -60.0);
        test.state.borrow_mut().ui.ai_card = crate::ui::ai_panel::AiCard { width: Some(500.0), height: None, shift: Some(shift) };
        test.root.redraw(&mut test.cx);
        test.draw_incremental(size);
        let put = card(&test);
        assert!((put.center().x - open.center().x - shift.x).abs() < 1.0 && (put.size.x - 500.0).abs() < 1.0, "{open:?} {put:?}");
        assert!((put.pos.y + put.size.y - foot - shift.y).abs() < 1.0, "{open:?} {put:?}");
        test.state.borrow_mut().ui.ai_card = Default::default();
        test.root.redraw(&mut test.cx);
        test.draw_incremental(size);
        assert_eq!(card(&test), open);

        // The wheel over it is the chat's, not what it covers.
        let ev = Event::Scroll(makepad_widgets_core::event::ScrollEvent {
            window_id: WindowId(1, 1),
            scroll: dvec2(0.0, 40.0),
            abs: open.center(),
            modifiers: Default::default(),
            handled_x: Default::default(),
            handled_y: Default::default(),
            is_mouse: true,
            time: 3.8,
            phase: makepad_widgets_core::studio::ScrollPhase::None,
        });
        {
            let mut s = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
        }
        assert!(matches!(&ev, Event::Scroll(e) if e.handled_x.get() && e.handled_y.get()));
        // A press on the card is the chat's; one on the 3D view folds it.
        let got = send(&mut test, down(dvec2(open.center().x, open.pos.y + 90.0), 4.0));
        assert!(got.is_empty(), "{got:?}");
        send(&mut test, up(dvec2(open.center().x, open.pos.y + 90.0), 4.05));
        let got = send(&mut test, down(dvec2(vp.pos.x + 60.0, vp.center().y), 5.0));
        assert!(got.contains(&false), "{got:?}");
        send(&mut test, up(dvec2(vp.pos.x + 60.0, vp.center().y), 5.05));
        test.state.borrow_mut().apply_core(&ShellAction::ShowAi(false));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(size);
        let rects = run(&mut test, 6.0);
        assert_eq!(*rects.last().unwrap(), pill, "back to the pill");
        assert_eq!(test.root.borrow::<FabShell>().unwrap().ai_panel(&mut test.cx).unwrap().widget_uid(), chat_uid);

        // The header's AI button and F10 do the same.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::ToggleAi) && test.state.borrow().ui.ai_visible());
        assert!(test.state.borrow_mut().apply_core(&ShellAction::ToggleAi) && !test.state.borrow().ui.ai_visible());
    }

    #[test]
    fn editor_browser_flyout_lists_design_print_product_and_opens_3d_tabs_in_mode() {
        use crate::ui::popover::{ui_actions, FabUiAction};

        let (mut cx, mut shell, mut state, _) = electronics_shell();
        show(&mut cx, &mut shell, &mut state, Origin::Design);
        state.apply_core(&ShellAction::SetModeling(true));
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));

        let plate = Instance::first(Editor::Viewport);

        // 1. Area editor flyout lists Design, Analysis, Print, Monitor, Product under "3D views" with Design active.
        let open = cx.capture_actions(|cx| shell.open_area_menu(cx, plate.tab(), Rect::default(), Some(&state)));
        let rows = ui_actions(&open).find_map(|a| match a {
            FabUiAction::OpenMenu { owner, items, .. } if *owner == AREA_MENU => Some(items.clone()),
            _ => None,
        }).expect("area menu opens");
        let v3d_idx = rows.iter().position(|r| r.label == "3D views").expect("3D views section");
        assert_eq!(rows[v3d_idx + 1].label, "Design");
        assert_eq!(rows[v3d_idx + 2].label, "Analysis");
        assert_eq!(rows[v3d_idx + 3].label, "Print");
        assert_eq!(rows[v3d_idx + 4].label, "Monitor");
        assert_eq!(rows[v3d_idx + 5].label, "Product");
        assert!(rows[v3d_idx + 1].current && (2..=5).all(|i| !rows[v3d_idx + i].current));

        // 2. Picking Product from the '+' new-tab menu adds a second 3D tab and enters Product mode.
        let add_open = cx.capture_actions(|cx| shell.open_add_menu(cx, plate.tab(), Rect::default(), Some(&state)));
        let add_rows = ui_actions(&add_open).find_map(|a| match a {
            FabUiAction::OpenMenu { owner, items, .. } if *owner == ADD_MENU => Some(items.clone()),
            _ => None,
        }).expect("add menu opens");
        let add_idx = add_rows.iter().position(|r| r.label == "3D views").expect("3D views in add menu");
        assert_eq!(add_rows[add_idx + 1].label, "Design");
        assert_eq!(add_rows[add_idx + 2].label, "Analysis");
        assert_eq!(add_rows[add_idx + 3].label, "Print");
        assert_eq!(add_rows[add_idx + 4].label, "Monitor");
        assert_eq!(add_rows[add_idx + 5].label, "Product");
        assert!(add_rows[add_idx + 1].current && (2..=5).all(|i| !add_rows[add_idx + i].current));

        let picked = cx.capture_actions(|cx| shell.add_menu_picked(cx, VIEW_PRODUCT, Some(&state)));
        for a in shell_actions(&picked) {
            state.apply_core(a);
        }
        shell.sync_with(&mut cx, &mut state);
        assert!(state.product_mode(), "new 3D tab opened in Product mode");
        let vp_area = state.ui.workspaces.current().tree.showing(Editor::Viewport).expect("viewport area");
        let (tabs, selected) = state.ui.workspaces.current().tree.stack_of(vp_area).expect("viewport stack");
        assert_eq!(tabs.len(), 2, "two 3D tabs now live in the stack");
        assert_eq!(tabs[selected].editor, Editor::Viewport);
        let second_plate = tabs[selected];
        assert_ne!(second_plate, plate);

        // 3. Switching back to the first 3D tab restores Design; switching to the second restores Product.
        let back = cx.capture_actions(|cx| shell.tab_pressed(cx, plate.tab(), Some(&state)));
        for a in shell_actions(&back) {
            state.apply_core(a);
        }
        assert!(state.modeling(), "first 3D tab restores Design mode");

        let fwd = cx.capture_actions(|cx| shell.tab_pressed(cx, second_plate.tab(), Some(&state)));
        for a in shell_actions(&fwd) {
            state.apply_core(a);
        }
        assert!(state.product_mode(), "second 3D tab restores Product mode");

        // 4. Switching a non-3D area (Project browser) to Analysis via the area menu replaces it with 3D in Analysis mode,
        //    and switching another non-3D area (Overrides) to Print opens 3D in Print mode.
        let plates_open = cx.capture_actions(|cx| shell.open_area_menu(cx, Editor::Plates.tab(), Rect::default(), Some(&state)));
        let plates_rows = ui_actions(&plates_open).find_map(|a| match a {
            FabUiAction::OpenMenu { owner, items, .. } if *owner == AREA_MENU => Some(items.clone()),
            _ => None,
        }).expect("plates area menu opens");
        assert!(plates_rows.iter().filter(|r| matches!(r.label.as_str(), "Design" | "Print" | "Analysis" | "Monitor" | "Product")).all(|r| !r.current));
        let to_analysis = cx.capture_actions(|cx| shell.area_menu_picked(cx, VIEW_ANALYSIS, Some(&state)));
        for a in shell_actions(&to_analysis) {
            state.apply_core(a);
        }
        shell.sync_with(&mut cx, &mut state);
        assert!(state.analysis_mode(), "switching non-3D area to Analysis opens 3D in Analysis mode");
        assert_eq!(state.print.overlay, fab_printability::SurfaceOverlay::All);
        let root_vp = state.ui.workspaces.current().tree.showing(Editor::Viewport).expect("viewport area");
        assert!(state.apply_core(&ShellAction::EditAreas(WorkspaceOp::Split {
            area: root_vp,
            side: Side::Right,
            editor: Editor::Overrides,
            align: SplitterAlign::FromB(320.0),
        })));
        shell.sync_with(&mut cx, &mut state);
        let _ = cx.capture_actions(|cx| shell.open_area_menu(cx, Editor::Overrides.tab(), Rect::default(), Some(&state)));
        let to_print = cx.capture_actions(|cx| shell.area_menu_picked(cx, VIEW_PRINT, Some(&state)));
        for a in shell_actions(&to_print) {
            state.apply_core(a);
        }
        shell.sync_with(&mut cx, &mut state);
        assert!(state.print_mode(), "switching non-3D area to Print opens 3D in Print mode");
    }

    #[test]
    fn dock_collapse_animates_smoothly_for_both_sides_and_cancels_on_reopen() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().ui.enter(Workspace::Design);
        test.draw_sized(dvec2(1600.0, 900.0));

        // 1. Left-side (pane A) horizontal collapse: split Library on Left, then close it.
        let vp = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Viewport).expect("viewport");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Split {
            area: vp,
            side: Side::Left,
            editor: Editor::Library,
            align: SplitterAlign::FromA(320.0),
        })));
        test.draw_sized(dvec2(1600.0, 900.0));
        let lib_area = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Library).expect("library area");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Close { area: lib_area })));
        test.draw_sized(dvec2(1600.0, 900.0));

        let mut left_widths = Vec::new();
        for step in 0..24 {
            test.step_next_frame(2.0 + step as f64 * 0.02);
            test.draw_sized(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let body = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Library.tab());
            if !body.is_empty() {
                left_widths.push(body.area().rect(&test.cx).size.x);
            } else {
                break;
            }
        }
        assert!(left_widths.len() >= 8, "pane-A collapse animates across frames: {left_widths:?}");
        assert!(left_widths.windows(2).all(|w| w[1] < w[0]), "pane-A widths shrink monotonically: {left_widths:?}");
        assert!(*left_widths.last().unwrap() < FIRST_PANE_WIDTH, "pane-A animates past FIRST_PANE_WIDTH floor: {left_widths:?}");
        // Smooth ease-in-out S-curve moves fastest in the middle, gentler at start and finish.
        let deltas: Vec<f64> = left_widths.windows(2).map(|w| w[0] - w[1]).collect();
        let mid_delta = deltas[deltas.len() / 2];
        assert!(mid_delta > deltas[0] && mid_delta > *deltas.last().unwrap(),
            "smooth ease-in-out peaks mid-flight (start={:.1}, mid={:.1}, end={:.1})", deltas[0], mid_delta, deltas.last().unwrap());
        assert!(test.root.borrow::<FabShell>().unwrap().collapse_anim.is_none());

        // 2. Bottom-side (pane B) vertical collapse: split Checks on Down, then close it.
        let vp = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Viewport).expect("viewport");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Split {
            area: vp,
            side: Side::Down,
            editor: Editor::Checks,
            align: SplitterAlign::FromB(280.0),
        })));
        test.draw_sized(dvec2(1600.0, 900.0));
        let checks_area = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Checks).expect("checks area");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Close { area: checks_area })));
        test.draw_sized(dvec2(1600.0, 900.0));

        let mut bottom_pane_heights = Vec::new();
        let mut bottom_body_heights = Vec::new();
        for step in 0..24 {
            test.step_next_frame(4.0 + step as f64 * 0.02);
            test.draw_sized(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            let body = dock.item(Editor::Checks.tab());
            if let Some(anim) = &shell.collapse_anim {
                let (_, pos, span) = dock.splitter_info(anim.splits[0].splitter_dock_id).expect("collapsing vertical splitter");
                bottom_pane_heights.push((span - pos).max(0.0));
                bottom_body_heights.push(body.area().rect(&test.cx).size.y);
            } else {
                break;
            }
        }
        assert!(bottom_pane_heights.len() >= 8, "vertical collapse animates across frames: {bottom_pane_heights:?}");
        assert!(bottom_pane_heights.windows(2).all(|h| h[1] < h[0]), "vertical pane heights shrink strictly monotonically: {bottom_pane_heights:?}");
        assert!(bottom_body_heights.windows(2).all(|h| h[1] <= h[0]), "vertical body heights shrink monotonically: {bottom_body_heights:?}");
        assert!(*bottom_pane_heights.last().unwrap() < 28.0, "vertical collapse slides the tab bar itself smoothly to zero: {bottom_pane_heights:?}");
        assert!(test.root.borrow::<FabShell>().unwrap().collapse_anim.is_none());

        // 3. Reopening a dock mid-collapse cancels the animation cleanly and restores the pane.
        let split_right = |test: &mut PartTest| {
            let vp = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Viewport).expect("viewport");
            assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Split {
                area: vp,
                side: Side::Right,
                editor: Editor::Overrides,
                align: SplitterAlign::FromB(320.0),
            })));
            test.draw_sized(dvec2(1600.0, 900.0));
        };
        split_right(&mut test);
        let area = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Overrides).expect("overrides area");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Close { area })));
        test.draw_sized(dvec2(1600.0, 900.0));
        test.step_next_frame(6.0);
        test.step_next_frame(6.04);
        test.draw_sized(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_some(), "still mid-collapse after 40ms");
        }
        split_right(&mut test);
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_none(), "reopening cancels in-flight collapse");
            let rect = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Overrides.tab()).area().rect(&test.cx);
            assert!(rect.size.x >= 300.0, "reopened pane restores full width: {rect:?}");
        }

        // 4. Real incremental-draw loop (no cx.redraw_all()) + real TabCloseWasPressed action
        //    on a nested multi-pane workspace after unsynced sash align drift:
        //    both the collapsing pane AND surviving nested panes repaint smoothly every frame.
        let mut nested = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = nested.state.borrow_mut();
            s.ui.enter(Workspace::Design);
            let cur = s.ui.workspaces.current;
            if let Some(def) = s.ui.workspaces.list.iter_mut().find(|d| d.id == cur) {
                def.tree = AreaTree::split(
                    SplitterAxis::Horizontal,
                    SplitterAlign::FromA(250.0),
                    AreaTree::area(Editor::Plates),
                    AreaTree::split(
                        SplitterAxis::Horizontal,
                        SplitterAlign::FromB(320.0),
                        AreaTree::area(Editor::Viewport),
                        AreaTree::split(
                            SplitterAxis::Vertical,
                            SplitterAlign::Weighted(0.5),
                            AreaTree::stack(&[Editor::Slicer, Editor::Printer], 0),
                            AreaTree::area(Editor::Overrides),
                        ),
                    ),
                )
                .numbered();
                def.shape += 1;
            }
        }
        nested.draw_sized(dvec2(1600.0, 900.0));
        // Introduce unsynced sash drift on a surviving split right before closing Plates.
        {
            let mut s = nested.state.borrow_mut();
            let tree = s.ui.workspaces.current().tree.clone();
            let right_split = tree.parent_split(tree.showing(Editor::Overrides).unwrap()).unwrap().0;
            let _ = s.ui.workspaces.edit(WorkspaceOp::Resize { split: right_split, align: SplitterAlign::Weighted(0.62) });
        }
        let dock_uid = {
            let shell = nested.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&nested.cx, ids!(main.dock)).widget_uid()
        };
        let close_actions = nested.cx.capture_actions(|cx| {
            cx.widget_action(dock_uid, DockAction::TabCloseWasPressed(Editor::Plates.tab()));
        });
        let emitted = nested.cx.capture_actions(|cx| {
            let mut s = nested.state.borrow_mut();
            nested.root.handle_event(cx, &Event::Actions(close_actions), &mut Scope::with_data(&mut *s));
        });
        let mut applied = false;
        for a in shell_actions(&emitted) {
            applied |= nested.state.borrow_mut().apply_core(a);
        }
        assert!(applied, "TabCloseWasPressed emits EditAreas(CloseTab) and applies");
        nested.root.redraw(&mut nested.cx);
        nested.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = nested.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_some(), "incremental draw starts collapse animation for nested workspace");
        }
        let mut inc_plates_widths = Vec::new();
        let mut inc_vp_xs = Vec::new();
        for step in 0..28 {
            nested.step_next_frame(10.0 + step as f64 * 0.02);
            nested.draw_incremental(dvec2(1600.0, 900.0));
            let shell = nested.root.borrow::<FabShell>().unwrap();
            let dock = shell.view.dock(&nested.cx, ids!(main.dock));
            let plates_body = dock.item(Editor::Plates.tab());
            let vp_body = dock.item(Editor::Viewport.tab());
            if !plates_body.is_empty() {
                inc_plates_widths.push(plates_body.area().rect(&nested.cx).size.x);
                inc_vp_xs.push(vp_body.area().rect(&nested.cx).pos.x);
            } else {
                break;
            }
        }
        assert!(inc_plates_widths.len() >= 8, "incremental nested collapse renders smooth frames: {inc_plates_widths:?}");
        assert!(inc_plates_widths.windows(2).all(|w| w[1] < w[0]), "collapsing pane shrinks smoothly: {inc_plates_widths:?}");
        assert!(inc_vp_xs.windows(2).all(|x| x[1] < x[0]), "surviving nested viewport shifts smoothly on incremental frames: {inc_vp_xs:?}");
        assert!(nested.root.borrow::<FabShell>().unwrap().collapse_anim.is_none());
    }

    #[test]
    fn startup_view_opens_3d_left_and_project_browser_right_even_after_saved_close() {
        let mut state = AppState::default();
        let tree = &state.ui.workspaces.current().tree;
        match tree {
            AreaTree::Split { axis, align, a, b, .. } => {
                assert_eq!(*axis, SplitterAxis::Horizontal, "startup splits horizontally");
                assert!(
                    matches!(*align, SplitterAlign::FromB(w) if (w - crate::workspaces::PLATES_START_W).abs() < 1e-6),
                    "Project browser docks on the right at PLATES_START_W: {align:?}"
                );
                assert_eq!(a.showing(Editor::Viewport), Some(a.id()), "left main area holds 3D view");
                assert_eq!(b.showing(Editor::Plates), Some(b.id()), "right dock holds Project browser");
            }
            other => panic!("expected horizontal split [Viewport | Plates], got {other:?}"),
        }
        assert!(tree.showing(Editor::Code).is_none());
        assert!(tree.showing(Editor::Slicer).is_none());
        assert!(tree.showing(Editor::Printer).is_none());
        assert!(tree.showing(Editor::Overrides).is_none());

        // Simulate closing Project browser in a previous session and switching to Electronics.
        assert!(state.apply_core(&ShellAction::ClosePlates));
        assert!(state.ui.workspaces.current().tree.showing(Editor::Plates).is_none());
        let ws_count = state.ui.workspaces.list.len();
        assert!(state.apply_core(&ShellAction::SetWorkspace(Workspace::Electronics)));
        assert_eq!(state.ui.kind(), Workspace::Electronics);

        // Next app launch restores the startup view without losing other workspaces.
        state.open_startup_view();
        assert_eq!(state.ui.workspaces.list.len(), ws_count, "other workspaces remain intact");
        assert_eq!(state.ui.kind(), Workspace::Design);
        assert!(state.modeling(), "startup opens in Design modeling mode");
        let reopened = &state.ui.workspaces.current().tree;
        assert!(reopened.showing(Editor::Viewport).is_some(), "3D view present");
        assert!(reopened.showing(Editor::Plates).is_some(), "Project browser docked on the right");
    }

    #[test]
    fn new_print_project_opens_3d_left_and_slicer_printers_dock_right() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.open_startup_view();
            s.open_print_project_view();
        }
        test.draw_sized(dvec2(1600.0, 900.0));

        let s = test.state.borrow();
        assert_eq!(s.ui.kind(), Workspace::Design);
        assert!(s.print_mode(), "new Print project starts in Print workflow");
        assert!(!s.modeling(), "new Print project is not in Design modeling mode");
        assert_eq!(s.render_mode(), RenderMode::Slice, "new Print project starts in Sliced workflow");
        assert!(s.ui.parts_sidebar && s.ui.part_sidebar, "floating Parts card is shown in 3D view");
        let tree = &s.ui.workspaces.current().tree;
        match tree {
            AreaTree::Split { axis, align, a, b, .. } => {
                assert_eq!(*axis, SplitterAxis::Horizontal, "Print project splits horizontally");
                assert!(
                    matches!(*align, SplitterAlign::FromB(w) if (w - crate::workspaces::PLATES_START_W).abs() < 1e-6),
                    "right dock sits at PLATES_START_W: {align:?}"
                );
                assert_eq!(a.showing(Editor::Viewport), Some(a.id()), "left area holds 3D view");
                let (tabs, selected) = b.stack_of(b.id()).expect("right area tab stack");
                let editors: Vec<Editor> = tabs.iter().map(|i| i.editor).collect();
                assert_eq!(editors, vec![Editor::Slicer, Editor::Printer], "right dock holds Slicer and Printers tabs");
                assert_eq!(selected, 1, "Printers tab is active in front");
            }
            other => panic!("expected horizontal split [Viewport | [Slicer, Printer]], got {other:?}"),
        }
        assert!(tree.showing(Editor::Plates).is_none(), "Project browser closed");
        assert!(tree.showing(Editor::Parts).is_none(), "Parts stays floating rather than docked");
    }

    #[test]
    fn selecting_project_keeps_the_browser_and_closing_it_collapses_smoothly() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        let alpha_card = PlateCard {
            id: "proj-alpha".into(),
            demo: false,
            group: String::new(),
            name: "Alpha Bracket".into(),
            modified: false,
            printer: String::new(),
            when: "now".into(),
            file: None,
            note: String::new(),
            why: String::new(),
            picture: None,
        };
        let on_bed_card = PlateCard {
            id: "proj-on-bed".into(),
            demo: false,
            group: String::new(),
            name: "Current Plate".into(),
            modified: false,
            printer: String::new(),
            when: "now".into(),
            file: None,
            note: String::new(),
            why: String::new(),
            picture: None,
        };
        {
            let mut s = test.state.borrow_mut();
            s.open_startup_view();
            s.plates.plates.push(alpha_card.clone());
            s.plates.plates.push(on_bed_card.clone());
            s.plates.on_bed = Some("proj-on-bed".into());
        }
        test.draw_sized(dvec2(1600.0, 900.0));

        // Opening a project leaves the Project browser where it is.
        let plates_widget = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Plates.tab())
        };
        let open_card = |test: &mut PartTest, card: &PlateCard| {
            test.cx.capture_actions(|cx| {
                let s = test.state.borrow();
                plates_widget.borrow_mut::<crate::ui::plates::FabPlatesPanel>().unwrap().open(cx, card, &s);
            })
        };

        let on_bed_actions = open_card(&mut test, &on_bed_card);
        assert!(
            !shell_actions(&on_bed_actions).any(|a| matches!(a, ShellAction::ClosePlates)),
            "clicking the already-open project keeps the Project browser"
        );
        assert!(
            !shell_actions(&on_bed_actions).any(|a| matches!(a, ShellAction::OpenPlate(_))),
            "already-open project does not reload unnecessarily"
        );

        let alpha_actions = open_card(&mut test, &alpha_card);
        assert!(
            shell_actions(&alpha_actions).any(|a| matches!(a, ShellAction::OpenPlate(id) if id == "proj-alpha")),
            "clicking another project opens it"
        );
        assert!(
            !shell_actions(&alpha_actions).any(|a| matches!(a, ShellAction::ClosePlates)),
            "clicking a project keeps the Project browser"
        );
        for a in shell_actions(&alpha_actions) {
            test.state.borrow_mut().apply_core(a);
        }
        assert!(test.state.borrow().ui.workspaces.current().tree.showing(Editor::Plates).is_some());

        // Applying ClosePlates smoothly collapses the right-hand Project browser dock while 3D expands.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::ClosePlates));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let anim = shell.collapse_anim.as_ref().expect("smooth collapse animation started");
            assert!(!anim.splits[0].side_a, "right-side Project browser dock collapses (side_a == false)");
        }
        let mut plates_widths = Vec::new();
        let mut vp_widths = Vec::new();
        for step in 0..28 {
            test.step_next_frame(20.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            let plates_body = dock.item(Editor::Plates.tab());
            let vp_body = dock.item(Editor::Viewport.tab());
            if !plates_body.is_empty() {
                plates_widths.push(plates_body.area().rect(&test.cx).size.x);
                vp_widths.push(vp_body.area().rect(&test.cx).size.x);
            } else {
                break;
            }
        }
        assert!(plates_widths.len() >= 8, "Project browser collapse animates over multiple frames: {plates_widths:?}");
        assert!(plates_widths.windows(2).all(|w| w[1] < w[0]), "Project browser width shrinks smoothly: {plates_widths:?}");
        assert!(vp_widths.windows(2).all(|w| w[1] > w[0]), "3D view expands smoothly as Project browser closes: {vp_widths:?}");
        assert!(test.root.borrow::<FabShell>().unwrap().collapse_anim.is_none(), "collapse finishes cleanly");
        assert!(test.state.borrow().ui.workspaces.current().tree.showing(Editor::Plates).is_none());
    }

    #[test]
    fn project_browser_new_project_options_and_ai_input_unfolds_the_chat() {
        use makepad_widgets_core::button::ButtonAction;
        use makepad_widgets_core::text_input::TextInputAction;

        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().open_startup_view();
        test.draw_sized(dvec2(1600.0, 900.0));

        let plates_area_before = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Plates).expect("Plates area");
        let plates_body = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Plates.tab())
        };
        assert!(plates_body.widget(&test.cx, ids!(tools.new)).is_empty(), "legacy toggle-styled New plate button removed");

        // All 3 new-project buttons emit the corresponding NewProjectKind action.
        for (btn_id, expected) in [
            (ids!(tools.new_projects.new_design), NewProjectKind::Design),
            (ids!(tools.new_projects.new_print), NewProjectKind::Print),
            (ids!(tools.new_projects.new_electronics), NewProjectKind::Electronics),
        ] {
            let btn = plates_body.button(&test.cx, btn_id);
            assert!(!btn.is_empty(), "new-project button {btn_id:?} exists");
            let uid = btn.widget_uid();
            let click = test.cx.capture_actions(|cx| {
                cx.widget_action(uid, ButtonAction::Clicked(KeyModifiers::default()));
            });
            let emitted = test.cx.capture_actions(|cx| {
                let mut s = test.state.borrow_mut();
                plates_body.handle_event(cx, &Event::Actions(click), &mut Scope::with_data(&mut *s));
            });
            assert!(
                shell_actions(&emitted).any(|a| matches!(a, ShellAction::NewProject(k) if *k == expected)),
                "clicking {btn_id:?} emits NewProject({expected:?})"
            );
        }

        // Top AI prompt input exists, carries a dimmed inline helper label, and submitting
        // unfolds the floating AI chat beside the Project browser.
        test.cx.with_vm(|vm| {
            let fab_mod = vm.module(id!(fab));
            let widgets = vm.module(id!(widgets));
            let dim = vm.value(fab_mod, id!(color_text_input_dim)).as_color().expect("color_text_input_dim");
            let placeholder = vm.value(fab_mod, id!(color_text_input_placeholder)).as_color().expect("color_text_input_placeholder");
            let dim_a = (dim & 0xff) as f64 / 255.0;
            let ph_a = (placeholder & 0xff) as f64 / 255.0;
            assert!(ph_a < dim_a * 0.55 && ph_a > dim_a * 0.35, "AI input placeholder alpha ({ph_a:.2}) should be dimmed vs dim ({dim_a:.2})");
            let walk_obj = |path: &str| {
                let mut cur = widgets;
                for part in path.split('.') {
                    cur = vm.value(cur, LiveId::from_str(part)).as_object().unwrap_or_else(|| panic!("missing {part} in {path}"));
                }
                cur
            };
            for path in [
                "FabPlatesPanel.ai_bar.ai_box.ai_input.draw_text",
                "FabAiPanel.chat.composer.input.draw_text",
            ] {
                let dt = walk_obj(path);
                for key in [id!(color_empty), id!(color_empty_hover), id!(color_empty_focus)] {
                    let v = vm.value(dt, key);
                    let got = v.as_color().or_else(|| {
                        let o = v.as_object()?;
                        vm.heap().as_shader_io(o)?;
                        vm.heap().proto(o).as_color()
                    });
                    assert_eq!(got, Some(placeholder), "{path}.{key} must use dimmed color_text_input_placeholder");
                }
            }
        });
        let ai_input = plates_body.text_input(&test.cx, ids!(ai_bar.ai_box.ai_input));
        assert!(!ai_input.is_empty(), "AI prompt input exists at top of Project browser");
        {
            let mut s = test.state.borrow_mut();
            plates_body.handle_event(&mut test.cx, &Event::NextFrame(NextFrameEvent::default()), &mut Scope::with_data(&mut *s));
        }
        assert!(
            ai_input.borrow().is_some_and(|ti| ti.animator_in_state(&test.cx, ids!(empty.on))),
            "empty AI prompt input settles into empty.on so color_empty renders"
        );
        let prompt = "Design a Mac Mini M4 under-desk mount and look up exact dimensions online";
        ai_input.set_text(&mut test.cx, prompt);
        let input_uid = ai_input.widget_uid();
        let ret = test.cx.capture_actions(|cx| {
            cx.widget_action(input_uid, TextInputAction::Returned(prompt.into(), KeyModifiers::default()));
        });
        let emitted = test.cx.capture_actions(|cx| {
            let mut s = test.state.borrow_mut();
            plates_body.handle_event(cx, &Event::Actions(ret), &mut Scope::with_data(&mut *s));
        });
        assert!(ai_input.text().is_empty(), "AI input clears after submission");
        let start_prompt = shell_actions(&emitted)
            .find_map(|a| match a {
                ShellAction::StartAiProject(text) if text == prompt => Some(text.clone()),
                _ => None,
            })
            .expect("submitting AI input emits StartAiProject");

        assert!(test.state.borrow_mut().apply_core(&ShellAction::StartAiProject(start_prompt)));
        test.draw_sized(dvec2(1600.0, 900.0));
        let tree_after = test.state.borrow().ui.workspaces.current().tree.clone();
        assert_eq!(tree_after.showing(Editor::Plates), Some(plates_area_before), "the Project browser stays");
        assert!(tree_after.showing(Editor::Viewport).is_some(), "3D view remains on the left");
        assert!(test.state.borrow().ui.ai_open, "the floating chat unfolds");
    }

    #[test]
    fn file_new_reopens_launch_view_live_on_drawn_shell() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        // Check File > New… menu item wires to the new-project command.
        let file_items = crate::ui::menus::file_menu(&test.state.borrow());
        assert_eq!(file_items[0].id, live_id!(file_new_plate));
        assert_eq!(file_items[0].label, "New…");
        assert!(matches!(
            crate::ui::menus::action_for(&test.state.borrow(), live_id!(file_new_plate)),
            Some(ShellAction::Command(ref c)) if c == "new plate"
        ));

        // Start in launch view, close Project browser, switch to Print mode + lay_flat, and draw.
        test.state.borrow_mut().open_startup_view();
        test.draw_sized(dvec2(1600.0, 900.0));
        {
            let mut s = test.state.borrow_mut();
            assert!(s.apply_core(&ShellAction::ClosePlates));
            s.apply_core(&ShellAction::SetModeling(false));
            s.ui.lay_flat = true;
        }
        test.draw_sized(dvec2(1600.0, 900.0));
        assert!(test.state.borrow().ui.workspaces.current().tree.showing(Editor::Plates).is_none());

        // Triggering File > New reopens the exact app launch design (3D left + Project browser right).
        test.state.borrow_mut().open_startup_view();
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let s = test.state.borrow();
            assert_eq!(s.ui.kind(), Workspace::Design);
            assert!(s.modeling());
            assert!(!s.ui.lay_flat);
            let tree = &s.ui.workspaces.current().tree;
            assert!(tree.showing(Editor::Viewport).is_some(), "3D view shown on left");
            assert!(tree.showing(Editor::Plates).is_some(), "Project browser docked on right");
        }
        let shell = test.root.borrow::<FabShell>().unwrap();
        assert!(shell.collapse_anim.is_none(), "opening launch view leaves no stale collapse animation");
        let dock = shell.view.dock(&test.cx, ids!(main.dock));
        let vp_w = dock.item(Editor::Viewport.tab()).area().rect(&test.cx).size.x;
        let plates_w = dock.item(Editor::Plates.tab()).area().rect(&test.cx).size.x;
        assert!(vp_w > 800.0 && plates_w > 300.0, "both 3D view ({vp_w}) and Project browser ({plates_w}) are laid out");
    }

    #[test]
    fn maximize_and_restore_area_animate_smoothly_including_nested_and_midflight_reversal() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().open_startup_view();
        test.draw_sized(dvec2(1600.0, 900.0));

        let vp_area = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Viewport).expect("3D area");
        let initial_vp_w = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab()).area().rect(&test.cx).size.x
        };
        let initial_plates_w = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Plates.tab()).area().rect(&test.cx).size.x
        };
        assert!(initial_vp_w > 800.0 && initial_plates_w > 250.0, "starting 2-pane layout: vp={initial_vp_w}, plates={initial_plates_w}");

        // 1. Clicking Maximize area on the 3D view smoothly animates the sibling pane to 0.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: Some(vp_area) })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let anim = shell.collapse_anim.as_ref().expect("Maximize starts smooth animation");
            assert_eq!(anim.kind, DockAnimKind::Maximize(vp_area));
            let nubs = shell.view.widget(&test.cx, ids!(area_nubs));
            let (_, is_restore) = nubs
                .borrow::<crate::ui::area_notch::FabAreaNotches>()
                .unwrap()
                .max_button_rect(&test.cx, Editor::Viewport.tab())
                .expect("maximizing area keeps notch button");
            assert!(is_restore, "notch flips to Restore icon immediately when maximizing");
        }
        let mut max_vp_widths = Vec::new();
        let mut max_plates_widths = Vec::new();
        for step in 0..28 {
            test.step_next_frame(10.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            let plates_body = dock.item(Editor::Plates.tab());
            let vp_body = dock.item(Editor::Viewport.tab());
            if shell.collapse_anim.is_some() {
                max_vp_widths.push(vp_body.area().rect(&test.cx).size.x);
                max_plates_widths.push(plates_body.area().rect(&test.cx).size.x);
            } else {
                break;
            }
        }
        assert!(max_vp_widths.len() >= 8, "Maximize animates across multiple frames: {max_vp_widths:?}");
        assert!(max_vp_widths.windows(2).all(|w| w[1] > w[0]), "3D view expands smoothly while maximizing: {max_vp_widths:?}");
        assert!(max_plates_widths.windows(2).all(|w| w[1] < w[0]), "sibling shrinks smoothly while maximizing: {max_plates_widths:?}");
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_none(), "Maximize finishes cleanly");
            assert_eq!(shell.maximized, Some(vp_area), "committed maximized state");
            let vp_w = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab()).area().rect(&test.cx).size.x;
            assert!(vp_w >= 1590.0, "maximized area fills dock width: {vp_w}");
        }

        // 2. Clicking Restore area smoothly animates the sibling pane back out from 0px without snapping.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: None })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let anim = shell.collapse_anim.as_ref().expect("Restore starts smooth animation");
            assert_eq!(anim.kind, DockAnimKind::Restore(vp_area));
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            let plates_w0 = dock.item(Editor::Plates.tab()).area().rect(&test.cx).size.x;
            assert!(plates_w0 <= 1.0, "Restore frame 0 starts at 0px sibling width with no snap: {plates_w0}");
        }
        let mut restore_vp_widths = Vec::new();
        let mut restore_plates_widths = Vec::new();
        for step in 0..28 {
            test.step_next_frame(20.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            if shell.collapse_anim.is_some() {
                restore_vp_widths.push(dock.item(Editor::Viewport.tab()).area().rect(&test.cx).size.x);
                restore_plates_widths.push(dock.item(Editor::Plates.tab()).area().rect(&test.cx).size.x);
            } else {
                break;
            }
        }
        assert!(restore_plates_widths.len() >= 8, "Restore animates across multiple frames: {restore_plates_widths:?}");
        assert!(restore_plates_widths.windows(2).all(|w| w[1] > w[0]), "sibling expands smoothly on Restore: {restore_plates_widths:?}");
        assert!(restore_vp_widths.windows(2).all(|w| w[1] < w[0]), "3D view shrinks smoothly back on Restore: {restore_vp_widths:?}");
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_none(), "Restore finishes cleanly");
            assert_eq!(shell.maximized, None, "committed restored state");
            let dock = shell.view.dock(&test.cx, ids!(main.dock));
            let vp_w = dock.item(Editor::Viewport.tab()).area().rect(&test.cx).size.x;
            let plates_w = dock.item(Editor::Plates.tab()).area().rect(&test.cx).size.x;
            assert!((vp_w - initial_vp_w).abs() <= 2.0, "restored 3D width {vp_w} matches initial {initial_vp_w}");
            assert!((plates_w - initial_plates_w).abs() <= 2.0, "restored sibling width {plates_w} matches initial {initial_plates_w}");
        }

        // 3. Mid-flight reversal: Restore triggered halfway through Maximize reverses from current pixel position.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: Some(vp_area) })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        for step in 0..6 {
            test.step_next_frame(30.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
        }
        let mid_plates_w = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(shell.collapse_anim.is_some(), "still mid-Maximize after 100ms");
            shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Plates.tab()).area().rect(&test.cx).size.x
        };
        assert!(mid_plates_w > 20.0 && mid_plates_w < initial_plates_w - 20.0, "mid-flight width: {mid_plates_w}");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: None })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let anim = shell.collapse_anim.as_ref().expect("mid-flight reversal starts Restore animation");
            assert_eq!(anim.kind, DockAnimKind::Restore(vp_area));
            assert!(
                (anim.splits[0].start_pane - mid_plates_w).abs() <= 6.0,
                "reversal starts smoothly from current pane width ({} vs {mid_plates_w})",
                anim.splits[0].start_pane
            );
        }
        for step in 0..24 {
            test.step_next_frame(32.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            if test.root.borrow::<FabShell>().unwrap().collapse_anim.is_none() {
                break;
            }
        }
        assert!(test.root.borrow::<FabShell>().unwrap().collapse_anim.is_none(), "reversed Restore finishes cleanly");

        // 4. Nested multi-axis split: maximizing an inner pane animates both horizontal and vertical splitters together.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Split {
            area: vp_area,
            side: Side::Down,
            editor: Editor::Code,
            align: SplitterAlign::Weighted(0.6),
        })));
        test.draw_sized(dvec2(1600.0, 900.0));
        let code_area = test.state.borrow().ui.workspaces.current().tree.showing(Editor::Code).expect("nested Code area");
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: Some(code_area) })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let anim = shell.collapse_anim.as_ref().expect("nested Maximize starts animation");
            assert_eq!(anim.splits.len(), 2, "animates both horizontal and vertical ancestor splitters");
        }
        let mut code_w = Vec::new();
        let mut code_h = Vec::new();
        for step in 0..28 {
            test.step_next_frame(40.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let rect = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Code.tab()).area().rect(&test.cx);
            if shell.collapse_anim.is_some() {
                code_w.push(rect.size.x);
                code_h.push(rect.size.y);
            } else {
                break;
            }
        }
        assert!(code_w.len() >= 8 && code_w.windows(2).all(|w| w[1] > w[0]), "nested Maximize widens Code smoothly: {code_w:?}");
        assert!(code_h.windows(2).all(|h| h[1] > h[0]), "nested Maximize heightens Code smoothly: {code_h:?}");
        assert_eq!(test.root.borrow::<FabShell>().unwrap().maximized, Some(code_area));

        // Restoring the nested maximized pane animates both axes smoothly back out.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::EditAreas(WorkspaceOp::Maximize { area: None })));
        test.root.redraw(&mut test.cx);
        test.draw_incremental(dvec2(1600.0, 900.0));
        let mut restore_w = Vec::new();
        let mut restore_h = Vec::new();
        for step in 0..28 {
            test.step_next_frame(50.0 + step as f64 * 0.02);
            test.draw_incremental(dvec2(1600.0, 900.0));
            let shell = test.root.borrow::<FabShell>().unwrap();
            let rect = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Code.tab()).area().rect(&test.cx);
            if shell.collapse_anim.is_some() {
                restore_w.push(rect.size.x);
                restore_h.push(rect.size.y);
            } else {
                break;
            }
        }
        assert!(restore_w.len() >= 8 && restore_w.windows(2).all(|w| w[1] < w[0]), "nested Restore narrows Code smoothly: {restore_w:?}");
        assert!(restore_h.windows(2).all(|h| h[1] < h[0]), "nested Restore shortens Code smoothly: {restore_h:?}");
        assert_eq!(test.root.borrow::<FabShell>().unwrap().maximized, None);
    }

    #[test]
    fn tab_toolbars_float_inset_with_aligned_editor_chips_while_card_headers_stay_flush() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().open_startup_view();
        test.draw_sized(dvec2(1600.0, 900.0));

        // 1. 3D viewport tab toolbar floats inset from all three top/side edges and segments into
        //    left and right floating pills without a connecting empty bar in the middle.
        test.draw_sized(dvec2(1600.0, 900.0));
        let shell = test.root.borrow::<FabShell>().unwrap();
        let dock = shell.view.dock(&test.cx, ids!(main.dock));
        let mx = crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_X;
        let mt = crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_TOP;
        let bh = crate::ui::area_notch::TOOLBAR_FLOAT_BAR_H;

        let vp = dock.item(Editor::Viewport.tab());
        let vp_rect = vp.area().rect(&test.cx);
        let modes_w = vp.widget(&test.cx, ids!(render_row.modes_row));
        let modes_rect = modes_w.area().rect(&test.cx);
        assert!((modes_rect.pos.x - (vp_rect.pos.x + mx)).abs() <= 1.0, "3D toolbar floats inset from left: modes={modes_rect:?} vp={vp_rect:?}");
        assert!((modes_rect.pos.y - (vp_rect.pos.y + mt)).abs() <= 1.0, "3D toolbar floats inset from top: modes={modes_rect:?} vp={vp_rect:?}");
        assert!(((vp_rect.pos.x + vp_rect.size.x) - (modes_rect.pos.x + modes_rect.size.x) - mx).abs() <= 1.0, "3D toolbar floats inset from right: modes={modes_rect:?} vp={vp_rect:?}");
        assert!((modes_rect.size.y - bh).abs() <= 1.0, "3D toolbar uses floating pill height: {modes_rect:?}");
        {
            let ts = modes_w.borrow::<crate::ui::widgets::FabToolScroll>().expect("modes_row is FabToolScroll");
            let pills = ts.pill_rects(&test.cx);
            assert_eq!(pills.len(), 2, "3D toolbar splits into left and right floating pills without empty middle: {pills:?}");
            let (left_pill, right_pill) = (pills[0], pills[1]);
            assert!((left_pill.pos.x - modes_rect.pos.x).abs() <= 1.0, "left pill anchors to left edge: {left_pill:?}");
            assert!(
                ((right_pill.pos.x + right_pill.size.x) - (modes_rect.pos.x + modes_rect.size.x)).abs() <= 1.0,
                "right pill anchors to right edge: {right_pill:?}"
            );
            let gap = right_pill.pos.x - (left_pill.pos.x + left_pill.size.x);
            assert!(gap > 300.0, "wide open gap between left and right 3D floating pills: gap={gap}, pills={pills:?}");
            let mid_pt = dvec2((left_pill.pos.x + left_pill.size.x + right_pill.pos.x) * 0.5, modes_rect.center().y);
            assert!(ts.contains_pill(&test.cx, left_pill.center()), "left pill absorbs hits");
            assert!(ts.contains_pill(&test.cx, right_pill.center()), "right pill absorbs hits");
            assert!(!ts.contains_pill(&test.cx, mid_pt), "empty gap between pills passes hits straight through to 3D scene");
        }

        // 2. Non-3D editors (e.g. Project browser) use the classic full-width flat tab toolbar (no floating pill inset).
        let plates = dock.item(Editor::Plates.tab());
        let plates_rect = plates.area().rect(&test.cx);
        let tools_w = plates.widget(&test.cx, ids!(tools));
        let tools_rect = tools_w.area().rect(&test.cx);
        assert!((tools_rect.pos.x - plates_rect.pos.x).abs() <= 1.0, "Plates toolbar sits flush left: tools={tools_rect:?} plates={plates_rect:?}");
        assert!((tools_rect.pos.y - plates_rect.pos.y).abs() <= 1.0, "Plates toolbar sits flush top: tools={tools_rect:?} plates={plates_rect:?}");
        assert!((tools_rect.size.x - plates_rect.size.x).abs() <= 1.0, "Plates toolbar spans full width: tools={tools_rect:?} plates={plates_rect:?}");
        assert!((tools_rect.size.y - crate::ui::area_notch::TOOLBAR_H).abs() <= 1.0, "Plates toolbar uses flat height: {tools_rect:?}");
        {
            let ts = tools_w.borrow::<crate::ui::widgets::FabToolScroll>().expect("plates tools is FabToolScroll");
            assert!(!ts.is_segmented(), "Project browser toolbar must use flat non-segmented bar");
        }

        // 3. Embedded Parts/Part sidebar card header stays flush inside its parent floating card (no nested outer margin).
        let card_rect = vp.view(&test.cx, ids!(model_ui.part_side.part_room.part_card)).area().rect(&test.cx);
        let side_bar_rect = vp.widget(&test.cx, ids!(model_ui.part_side.part_room.part_card.side_body.side_bar)).area().rect(&test.cx);
        assert!(
            (side_bar_rect.pos.x - card_rect.pos.x).abs() <= 4.0 && (side_bar_rect.pos.y - card_rect.pos.y).abs() <= 4.0,
            "sidebar card header stays flush inside floating card: bar={side_bar_rect:?} card={card_rect:?}"
        );
        drop(shell);

        // 4. Switching to Analysis mode shrinks the left pill to the mode switcher and widens the right pill for analysis filters.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::SetPlateMode(PlateMode::Analysis)));
        test.draw_sized(dvec2(1600.0, 900.0));
        test.draw_sized(dvec2(1600.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let vp = shell.view.dock(&test.cx, ids!(main.dock)).item(Editor::Viewport.tab());
            let modes_w = vp.widget(&test.cx, ids!(render_row.modes_row));
            let ts = modes_w.borrow::<crate::ui::widgets::FabToolScroll>().unwrap();
            let pills = ts.pill_rects(&test.cx);
            assert_eq!(pills.len(), 2, "Analysis mode keeps 2 separate floating pills: {pills:?}");
            assert!(pills[0].size.x < 340.0, "Analysis left pill hugs just chip + mode switcher: {:?}", pills[0]);
            assert!(pills[1].size.x > 420.0, "Analysis right pill hugs view filters + Pins + View options: {:?}", pills[1]);
        }
    }

    #[test]
    fn save_changes_prompt_modal_handles_save_discard_cancel_and_shortcuts() {
        let mut test = PartTest::new(|vm| {
            register_families(vm);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabShell{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().open_startup_view();
        test.draw_sized(dvec2(1400.0, 900.0));

        // 1. Opening for an untitled project shows "Save…" and names the project.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::AskSaveChanges(Some(SavePrompt {
            name: "Untitled 47".into(),
            has_file: false,
        }))));
        test.draw_sized(dvec2(1400.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let ask = shell.view.widget(&test.cx, ids!(save_ask));
            assert_eq!(
                ask.label(&test.cx, ids!(modal.title)).text(),
                "Save changes to \u{201c}Untitled 47\u{201d} before creating a new project?"
            );
            assert_eq!(ask.button(&test.cx, ids!(modal.save)).text(), "Save\u{2026}");
            assert!(ask.modal(&test.cx, ids!(modal)).is_open());

            // Dialog buttons match the Prepare print button's style: transparent resting fill with
            // 1px border (accent border/ink for Save, neutral border/ink for Don't Save & Cancel),
            // never a solid active-state blue fill.
            let read_vec4 = |cx: &mut Cx, dv: &DrawVars, name: LiveId| -> [f32; 4] {
                let mut v = [f32::NAN; 4];
                dv.get_uniform(cx, name, &mut v);
                v
            };
            let read_f32 = |cx: &mut Cx, dv: &DrawVars, name: LiveId| -> f32 {
                let mut v = [f32::NAN; 1];
                dv.get_uniform(cx, name, &mut v);
                v[0]
            };
            let save_btn = ask.button(&test.cx, ids!(modal.save));
            let discard_btn = ask.button(&test.cx, ids!(modal.discard));
            let cancel_btn = ask.button(&test.cx, ids!(modal.cancel));
            drop(shell);

            {
                let sb = save_btn.borrow().unwrap();
                let bg = read_vec4(&mut test.cx, &sb.draw_bg.draw_vars, live_id!(color));
                let border_sz = read_f32(&mut test.cx, &sb.draw_bg.draw_vars, live_id!(border_size));
                let border = read_vec4(&mut test.cx, &sb.draw_bg.draw_vars, live_id!(border_color));
                assert_eq!(bg[3], 0.0, "Save button must have transparent fill at rest (no solid active fill): {bg:?}");
                assert_eq!(border_sz, 1.0, "Save button has 1px outline like Prepare print");
                assert!(border[3] > 0.5 && border[2] > border[0], "Save button uses accent border like Prepare print: {border:?}");
                assert!(sb.draw_text.color.z > sb.draw_text.color.x, "Save button uses accent text like Prepare print: {:?}", sb.draw_text.color);
            }
            for btn in [discard_btn, cancel_btn] {
                let b = btn.borrow().unwrap();
                assert_eq!(read_vec4(&mut test.cx, &b.draw_bg.draw_vars, live_id!(color))[3], 0.0, "secondary dialog button has transparent fill at rest");
                assert_eq!(read_f32(&mut test.cx, &b.draw_bg.draw_vars, live_id!(border_size)), 1.0, "secondary dialog button has 1px outline");
                assert!(read_vec4(&mut test.cx, &b.draw_bg.draw_vars, live_id!(border_color))[3] > 0.0, "secondary dialog button border is visible");
            }
        }

        // Clicking Save… emits ResolveSaveChanges(Save).
        let save_pt = {
            let shell = test.root.borrow::<FabShell>().unwrap();
            shell.view.widget(&test.cx, ids!(save_ask)).button(&test.cx, ids!(modal.save)).area().rect(&test.cx).center()
        };
        let mut choices: Vec<SavePromptChoice> = Vec::new();
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: save_pt, button: MouseButton::PRIMARY, window_id: test.window.window_id(), modifiers: Default::default(), time: 0.1, handled: Default::default() }),
            Event::MouseUp(MouseUpEvent { abs: save_pt, button: MouseButton::PRIMARY, window_id: test.window.window_id(), modifiers: Default::default(), time: 0.15 }),
        ] {
            let actions = test.cx.capture_actions(|cx| {
                let mut s = test.state.borrow_mut();
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *s));
            });
            for a in &actions {
                if let Some(ShellAction::ResolveSaveChanges(c)) = a.downcast_ref::<ShellAction>() {
                    choices.push(*c);
                }
            }
            if !actions.is_empty() {
                let actions_ev = Event::Actions(actions);
                let more = test.cx.capture_actions(|cx| {
                    let mut s = test.state.borrow_mut();
                    test.root.handle_event(cx, &actions_ev, &mut Scope::with_data(&mut *s));
                });
                for a in &more {
                    if let Some(ShellAction::ResolveSaveChanges(c)) = a.downcast_ref::<ShellAction>() {
                        choices.push(*c);
                    }
                }
            }
        }
        test.cx.fingers = Default::default();
        assert_eq!(choices, vec![SavePromptChoice::Save]);
        assert!(test.state.borrow_mut().apply_core(&ShellAction::ResolveSaveChanges(SavePromptChoice::Save)));
        assert!(test.state.borrow().ui.save_ask.is_none());
        test.draw_sized(dvec2(1400.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            assert!(!shell.view.widget(&test.cx, ids!(save_ask)).modal(&test.cx, ids!(modal)).is_open());
        }

        // 2. Opening for a saved project shows "Save" (without ellipsis), and Enter / Cmd+D / Cancel work.
        assert!(test.state.borrow_mut().apply_core(&ShellAction::AskSaveChanges(Some(SavePrompt {
            name: "Bracket".into(),
            has_file: true,
        }))));
        test.draw_sized(dvec2(1400.0, 900.0));
        {
            let shell = test.root.borrow::<FabShell>().unwrap();
            let ask = shell.view.widget(&test.cx, ids!(save_ask));
            assert_eq!(ask.button(&test.cx, ids!(modal.save)).text(), "Save");
        }

        // Enter resolves as Save; Cmd+D resolves as Discard.
        let key_choice = |test: &mut PartTest, key_code: KeyCode, modifiers: KeyModifiers| -> Vec<SavePromptChoice> {
            let ev = Event::KeyDown(KeyEvent { key_code, is_repeat: false, modifiers, time: 0.2 });
            let actions = test.cx.capture_actions(|cx| {
                let mut s = test.state.borrow_mut();
                test.root.widget(cx, ids!(save_ask)).handle_event(cx, &ev, &mut Scope::with_data(&mut *s));
            });
            actions.iter().filter_map(|a| match a.downcast_ref::<ShellAction>() {
                Some(ShellAction::ResolveSaveChanges(c)) => Some(*c),
                _ => None,
            }).collect()
        };
        assert_eq!(key_choice(&mut test, KeyCode::ReturnKey, KeyModifiers::default()), vec![SavePromptChoice::Save]);
        assert_eq!(
            key_choice(&mut test, KeyCode::KeyD, KeyModifiers { logo: true, ..Default::default() }),
            vec![SavePromptChoice::Discard]
        );
        assert_eq!(
            key_choice(&mut test, KeyCode::KeyS, KeyModifiers { logo: true, ..Default::default() }),
            vec![SavePromptChoice::Save]
        );

        // Clicking Don't Save emits Discard; clicking Cancel emits Cancel.
        let click_modal_btn = |test: &mut PartTest, btn: &[LiveId]| -> Vec<SavePromptChoice> {
            let pt = {
                let shell = test.root.borrow::<FabShell>().unwrap();
                shell.view.widget(&test.cx, ids!(save_ask)).button(&test.cx, btn).area().rect(&test.cx).center()
            };
            let mut out = Vec::new();
            for ev in [
                Event::MouseDown(MouseDownEvent { abs: pt, button: MouseButton::PRIMARY, window_id: test.window.window_id(), modifiers: Default::default(), time: 0.3, handled: Default::default() }),
                Event::MouseUp(MouseUpEvent { abs: pt, button: MouseButton::PRIMARY, window_id: test.window.window_id(), modifiers: Default::default(), time: 0.35 }),
            ] {
                let actions = test.cx.capture_actions(|cx| {
                    let mut s = test.state.borrow_mut();
                    test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *s));
                });
                let actions_ev = Event::Actions(actions);
                let more = test.cx.capture_actions(|cx| {
                    let mut s = test.state.borrow_mut();
                    test.root.handle_event(cx, &actions_ev, &mut Scope::with_data(&mut *s));
                });
                for a in &more {
                    if let Some(ShellAction::ResolveSaveChanges(c)) = a.downcast_ref::<ShellAction>() {
                        out.push(*c);
                    }
                }
            }
            test.cx.fingers = Default::default();
            out
        };
        assert_eq!(click_modal_btn(&mut test, ids!(modal.discard)), vec![SavePromptChoice::Discard]);
        assert_eq!(click_modal_btn(&mut test, ids!(modal.cancel)), vec![SavePromptChoice::Cancel]);
    }
