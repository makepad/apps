    use super::*;
    use fab_elec_import::library::{Converted, Origin, Raw};
    use fab_elec_import::Issue;
    use makepad_widgets::Cx;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Mutex};
    use std::time::{Duration, Instant};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let time = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock follows the epoch").as_nanos();
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!("fab-part-import-{}-{time}-{next}", std::process::id())))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    /// Every request is synthetic; a one-shot gate holds the first request until the test releases it.
    struct Fake {
        jobs: AtomicUsize,
        requests: AtomicUsize,
        in_flight: AtomicUsize,
        peak: AtomicUsize,
        reply: Box<dyn Fn(&str) -> Response + Send + Sync>,
        gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    }

    impl Fake {
        fn new(reply: impl Fn(&str) -> Response + Send + Sync + 'static) -> Arc<Self> {
            Arc::new(Self {
                jobs: AtomicUsize::new(0), requests: AtomicUsize::new(0),
                in_flight: AtomicUsize::new(0), peak: AtomicUsize::new(0),
                reply: Box::new(reply), gate: Mutex::new(None),
            })
        }
        fn fetcher(self: &Arc<Self>) -> Fetcher {
            let fake = self.clone();
            Arc::new(move |cancel| {
                fake.jobs.fetch_add(1, Ordering::SeqCst);
                let fake = fake.clone();
                Box::new(move |url: &str| fake.get(&cancel, url))
            })
        }
        fn get(&self, cancel: &CancelToken, url: &str) -> Result<Response, String> {
            self.requests.fetch_add(1, Ordering::SeqCst);
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            let gate = self.gate.lock().expect("gate lock").take();
            if let Some((started, open)) = gate {
                started.send(()).expect("test waits for first request");
                open.recv_timeout(Duration::from_secs(60)).expect("test opens first request's gate");
            }
            let result = if cancel.is_cancelled() { Err("cancelled".into()) } else { Ok((self.reply)(url)) };
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            result
        }
        fn hold(&self) -> (mpsc::Receiver<()>, Release) {
            let (started_tx, started_rx) = mpsc::channel();
            let (open_tx, open_rx) = mpsc::channel();
            *self.gate.lock().expect("gate lock") = Some((started_tx, open_rx));
            (started_rx, Release(Some(open_tx)))
        }
    }

    // Release on an assertion failure too, so the test cannot leave a worker stuck on its gate.
    struct Release(Option<mpsc::Sender<()>>);
    impl Drop for Release {
        fn drop(&mut self) {
            if let Some(open) = self.0.take() { let _ = open.send(()); }
        }
    }

    #[test]
    fn the_url_guard_allows_only_the_two_part_service_shapes() {
        for number in ["C1", "C123456789012"] {
            assert!(allowed(&Lcsc::component_url(number)), "builder URL for {number} is allowed");
        }
        for uuid in ["a".to_string(), "0123456789abcdefABCDEF".into(), "a".repeat(64)] {
            assert!(allowed(&Lcsc::model_url(&uuid)), "builder URL for {uuid} is allowed");
        }
        let component = Lcsc::component_url("C2040");
        let model = Lcsc::model_url("aBc123");
        let refused = vec![
            component.replacen("https:", "http:", 1), model.replacen("https:", "http:", 1),
            component.replace("easyeda.com", "easyeda.com.example"),
            model.replace("modules.easyeda.com", "modules.easyeda.com.example"),
            component.replace("easyeda.com", "easyeda.com:443"),
            model.replace("easyeda.com", "easyeda.com:443"),
            component.replace("/components?", "/extra/components?"), format!("{model}/extra"),
            Lcsc::model_url(".."), Lcsc::model_url("../x"), Lcsc::model_url(""),
            Lcsc::component_url("C"), Lcsc::component_url("C1234567890123"), Lcsc::component_url("C12x"),
            Lcsc::component_url("c1"), Lcsc::component_url("C١"),
            Lcsc::model_url("xyz"), Lcsc::model_url(&"a".repeat(65)),
            format!("{component}&extra=1"), format!("{model}?extra=1"),
            component.replace("6.4.19.5", "6.4.19.6"), format!("{component}#fragment"), format!("{model}#fragment"),
        ];
        let cancel = CancelToken::new();
        for url in refused {
            assert!(!allowed(&url), "URL outside the two exact service shapes must be refused: {url}");
            let error = part_request(&cancel, &url).expect_err("refused URLs must return before any network request");
            assert!(error.contains(&url) && error.contains("not an allowed"), "guard names the refused URL: {error}");
        }
    }

    struct Example;

    impl Source for Example {
        fn folder(&self) -> &'static str { "lcsc" }
        fn version(&self) -> u32 { 7 }
        fn number(&self, text: &str) -> Result<String, Issue> { Lcsc.number(text) }
        fn fetch(&self, number: &str, get: &mut dyn FnMut(&str) -> Result<Vec<u8>, ImportError>, raw: &mut Raw)
            -> Result<(), ImportError>
        {
            raw.put("part.txt", get(&format!("https://parts.example/part/{number}"))?);
            Ok(())
        }
        fn convert(&self, number: &str, raw: &Raw) -> Result<Converted, Issue> {
            use fab_elec_import::{glb::write_glb, Material, MeshBuilder, Normals};
            match raw.get("part.txt").expect("synthetic response is stored") {
                b"no mesh" => return Ok(Converted { part: format!("// {number}\n"), mesh: None, warnings: vec![] }),
                b"unsupported" => return Err(Issue::new(1, "shape", "an unsupported shape")),
                b"invalid mesh" => return Ok(Converted { part: format!("// {number}\n"), mesh: Some(b"not a glb".to_vec()), warnings: vec![] }),
                _ => {}
            }
            let mut builder = MeshBuilder::new();
            let grey = builder.add_material(Material::named("body"));
            let base = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
            let normals = Normals::Crease { domain: 0, angle: 0.5 };
            assert!(builder.polygon(grey, &[base[3], base[2], base[1], base[0]], normals), "the base is a polygon");
            for i in 0..4 {
                assert!(builder.polygon(grey, &[base[i], base[(i + 1) % 4], [0.0, 0.0, 2.0]], normals),
                    "pyramid side {i} is a triangle");
            }
            Ok(Converted {
                part: format!("// {number}\nbody: {{mesh: \"{number}.glb\"}}\n"),
                mesh: Some(write_glb(&builder.finish())), warnings: vec![],
            })
        }
    }

    fn example_reply(url: &str) -> Response {
        let number = url.strip_prefix("https://parts.example/part/").expect("only synthetic part URLs are fetched");
        let (status, body) = match number {
            "C2" => (500, Vec::new()),
            "C3" => (200, b"no mesh".to_vec()),
            "C5" => (200, b"unsupported".to_vec()),
            "C6" => (200, b"invalid mesh".to_vec()),
            _ => (200, number.as_bytes().to_vec()),
        };
        Response { status, headers: Vec::new(), body }
    }

    fn paths(numbers: &[&str]) -> Vec<(String, String)> {
        numbers.iter().map(|n| (n.to_string(), format!("parts/lcsc/{n}.glb"))).collect()
    }

    fn next_result(models: &mut PartModels, pool: &TaskPool) -> Finished {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(result) = models.poll(pool) {
                return result;
            }
            assert!(Instant::now() < deadline, "model worker did not finish within the deadline");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn done(models: &mut PartModels, pool: &TaskPool) -> Finished {
        let result = next_result(models, pool);
        assert!(!models.running(), "completion leaves no run active");
        assert!(models.job().is_none(), "completion leaves no current job id");
        assert!(models.poll(pool).is_none(), "completion is returned only once");
        result
    }

    #[test]
    fn fetchable_keeps_only_canonical_mesh_paths_once_in_path_order() {
        let other = ["parts/lcsc/c12.glb", "parts/other/C1.glb", "parts/lcsc/C1.obj",
            "parts/lcsc/sub/C1.glb", "x.glb", "x.glb"];
        let mut missing: Vec<String> = other.iter().map(|p| p.to_string()).collect();
        missing.extend(["parts/lcsc/C4.glb", "parts/lcsc/C1.glb", "parts/lcsc/C4.glb"].map(str::to_string));
        let (models, rest) = fetchable(&Example, &missing);
        assert_eq!(models, paths(&["C1", "C4"]), "fetchable models are canonical, sorted by path and unique");
        assert_eq!(rest, other, "other paths keep their original spelling, order and duplicates");
        let defaults = PartModels::new(); // Construction alone does not create a fetcher or make a request.
        assert_eq!(defaults.library.root(), makepad_fab_settings::home::user_home().join(".makepad/fab/parts"),
            "default construction uses the person's part library");
        assert!(!defaults.running() && defaults.job().is_none(), "default construction starts no work");
    }

    #[test]
    fn runs_fetch_once_cache_models_and_reuse_the_library() {
        use makepad_widgets::jobs::{board, JobEnd};
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let fake = Fake::new(example_reply);
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        assert_eq!(models.library.root(), root.0, "injected library root is retained");
        models.want(&pool, paths(&["C4", "C2", "C1"]));
        let job = models.job().expect("running import has a board job");
        let result = done(&mut models, &pool);
        assert!(!result.cancelled, "normal completion is not cancelled");
        assert_eq!(result.models.len(), 2, "two good parts yield two models");
        assert_eq!(result.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C4", "C1"],
            "successful models stay in request order across a failure");
        let files: BTreeMap<_, _> = models.library.meshes(&Example).into_iter().collect();
        for model in &result.models {
            assert_eq!(model.path, format!("parts/lcsc/{}.glb", model.number), "model keeps the requested project path");
            assert_eq!(Path::new(&model.key), files[&model.number], "the worker and a fresh library listing use the same mesh key");
            let cached = MeshCache::shared().get(Path::new(&model.key)).expect("the worker's key resolves to a usable mesh");
            let bytes = std::fs::read(&files[&model.number]).expect("library holds the converted mesh");
            assert_eq!(cached.sha256.as_ref(), makepad_core_util::sha256::sha256_hex(&bytes), "the cache used the exact library bytes");
            assert_eq!(model.origin, Origin::Fetched, "first import is a download");
        }
        assert_eq!(result.failed.len(), 1, "only the failed number is reported as failed");
        assert!(result.failed[0].contains("C2") && result.failed[0].contains("status 500") && result.failed[0].contains("try again"),
            "failure names the number, HTTP status and remedy: {}", result.failed[0]);
        assert_eq!(result.line, format!("3D models: 1 failed ({})", result.failed[0]),
            "a partial run reports its failure without announcing the two downloads");
        assert!(!result.line.contains("successfully") && !result.line.contains('!'), "result wording stays plain");
        // a failed job stays on the board; a plain done one this quick leaves it (the board's fleeting rule)
        assert!(board().get(job).is_none_or(|finished| matches!(finished.end, JobEnd::Done { next: None })),
            "a part without a model is logged and keeps its box: the run ends done, never failed");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "one request per number, including the failure");
        assert_eq!(fake.jobs.load(Ordering::SeqCst), 1, "the whole run uses one fetcher");

        models.want(&pool, paths(&["C1", "C2", "C4"]));
        assert!(!models.running() && models.pending.is_empty(), "a repeat want starts no work for landed or failed numbers");

        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, paths(&["C1", "C4"]));
        let job = models.job().expect("library run has a board job");
        let result = done(&mut models, &pool);
        assert_eq!(result.models.len(), 2, "library run returns both models");
        assert!(result.models.iter().all(|m| m.origin == Origin::Library), "second run reads unchanged library entries");
        assert!(result.failed.is_empty() && !result.cancelled, "library run has no failure or cancellation");
        assert!(result.line.is_empty(), "two library hits produce no success notice");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "library hits make no further request");
        assert_eq!(fake.jobs.load(Ordering::SeqCst), 2, "each run creates just one fetcher");
        assert!(board().get(job).is_none_or(|finished| matches!(finished.end, JobEnd::Done { .. })),
            "all-good run ends as done, or leaves the board as a fleeting success");

        std::fs::write(models.library.entry_dir(&Example, "C1").join("convert.txt"), "converter 6\n")
            .expect("simulate an older converter marker");
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, paths(&["C1"]));
        let result = done(&mut models, &pool);
        assert_eq!(result.models[0].origin, Origin::Reconverted, "older library entry reconverts from its raw data");
        assert_eq!(result.models.len(), 1, "only the reconverted library model is returned");
        assert!(result.line.is_empty(), "a successful reconversion produces no notice");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "reconversion does not download again");

        let (started, release) = fake.hold();
        models.want(&pool, paths(&["C7", "C8"]));
        let first_job = models.job().expect("first serial batch has a job");
        started.recv_timeout(Duration::from_secs(60)).expect("first serial batch reaches its gate");
        models.want(&pool, paths(&["C8", "C7", "C9", "C9"]));
        assert_eq!(models.job(), Some(first_job), "a second want preserves the running job");
        assert_eq!(models.pending, paths(&["C9"]), "the queue accepts only distinct new numbers");
        drop(release);
        let first = next_result(&mut models, &pool);
        assert_eq!(first.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C7", "C8"],
            "the running batch finishes before queued wants");
        assert!(models.job().is_some_and(|job| job != first_job), "poll starts the pending batch as a new job");
        let second = done(&mut models, &pool);
        assert_eq!(second.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C9"],
            "duplicate wants land each new number only once");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 6, "overlapping wants add one request per distinct new number");
        assert_eq!(fake.peak.load(Ordering::SeqCst), 1, "at most one request is ever in flight across runs");
    }

    #[test]
    fn missing_and_refused_models_are_explained() {
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let fake = Fake::new(example_reply);
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, paths(&["C3", "C5", "C6"]));
        let result = done(&mut models, &pool);
        assert!(result.models.is_empty(), "missing, refused and invalid meshes add no model");
        assert_eq!(result.failed.len(), 3, "each unusable model has one failure");
        assert!(result.failed[0].contains("C3") && result.failed[0].contains("has no 3D model in the part service")
            && result.failed[0].contains("keep its plain body"), "no-mesh failure names the number, reason and next step: {}", result.failed[0]);
        assert!(result.failed[1].contains("C5") && result.failed[1].contains("converter 7") && result.failed[1].contains("newer Fab"),
            "refused conversion names the number, converter and next step: {}", result.failed[1]);
        assert!(result.failed[2].contains("C6") && result.failed[2].contains("could not be loaded") && result.failed[2].contains("glb"),
            "mesh-cache failure names the number and parsing issue: {}", result.failed[2]);
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "each failed model uses only its synthetic request");
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, paths(&["C3", "C5", "C6"]));
        assert_eq!(done(&mut models, &pool).failed.len(), 3, "stored unsuccessful conversions remain failures");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "missing and unusable models retain their downloads too");
    }

    #[test]
    fn import_failures_back_off_across_sessions_and_success_clears_the_record() {
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let fake = Fake::new(example_reply);
        let path = root.0.join("backoff.tsv");
        for (count, days) in [(1, 1), (2, 7), (3, 30), (4, 30)] {
            if count > 1 {
                std::fs::write(&path, format!("C2\t0\t{}\n", count - 1)).expect("expire the previous failure");
            }
            let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
            let before = unix_now();
            models.want(&pool, paths(&["C2"]));
            let result = done(&mut models, &pool);
            assert_eq!(result.failed.len(), 1, "attempt {count} reports its failure");
            let saved = std::fs::read_to_string(&path).expect("the failure wrote backoff.tsv");
            let until: u64 = saved.split('\t').nth(1).expect("a next-try field").parse().expect("Unix seconds");
            assert_eq!(models.known.get("C2"), Some(&Some(until)), "the open session honors the same retry deadline as the library");
            assert_eq!(saved, format!("C2\t{until}\t{count}\n"), "each failure updates one TSV record for its number");
            let delay = days * 24 * 60 * 60;
            assert!((before + delay..=unix_now() + delay).contains(&until),
                "failure {count} backs off for {days} days");

            let mut reopened = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
            reopened.want(&pool, paths(&["C2"]));
            let skipped = done(&mut reopened, &pool);
            assert!(skipped.models.is_empty() && skipped.failed.is_empty() && skipped.line.is_empty(),
                "an active backoff skips the number silently");
            assert_eq!(fake.requests.load(Ordering::SeqCst), count, "a new session honors the deadline without a request");
            assert_eq!(std::fs::read_to_string(&path).expect("read backoff after skip"), saved,
                "skipping a number preserves its deadline and failure count");
        }
        let retained = std::fs::read_to_string(&path).expect("unrelated failure record");
        std::fs::write(&path, format!("{retained}C1\t0\t2\n")).expect("seed an expired retry for a good part");
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, paths(&["C1", "C2"]));
        let result = done(&mut models, &pool);
        assert_eq!(result.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C1"],
            "the expired retry succeeds alongside an active backoff");
        assert_eq!(std::fs::read_to_string(&path).expect("read backoff after success"), retained,
            "success removes only that number's failure history");
    }

    #[test]
    fn service_pause_returns_the_untouched_tail_and_resumes_it_in_order() {
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let attempts = AtomicUsize::new(0);
        let fake = Fake::new(move |url| {
            let mut reply = example_reply(url);
            if url.ends_with("/C4") && attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                reply.status = 429;
                reply.headers.push(("retry-after".into(), "120".into()));
            } else if url.ends_with("/C8") {
                reply.status = 503;
                reply.headers.push(("retry-after".into(), "later".into()));
            }
            reply
        });
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        let before = unix_now();
        models.want(&pool, paths(&["C1", "C4", "C7"]));
        let result = done(&mut models, &pool);
        let until = models.resume_at().expect("poll exposes the service deadline");
        assert!((before + 120..=unix_now() + 120).contains(&until), "429 honors numeric Retry-After seconds");
        assert!(result.line.contains("429") && result.line.contains(&until.to_string()), "poll reports the pause status and time");
        assert!(result.failed.is_empty() && !result.cancelled, "a service pause is neither a part failure nor a cancellation");
        assert_eq!(result.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C1"],
            "the model completed before the pause is delivered");
        let log = std::fs::read_to_string(root.0.join("requests.log")).expect("read synthetic request log");
        assert_eq!(log.lines().map(|l| l.split_whitespace().nth(1)).collect::<Vec<_>>(), [Some("C1"), Some("C4")],
            "the worker stops at the second number without requesting the third");
        assert_eq!(models.pending, paths(&["C4", "C7"]), "the paused number and its untouched successor stay pending");
        assert!(!root.0.join("backoff.tsv").exists(), "neither the paused nor the unattempted number gets a backoff record");

        models.want(&pool, paths(&["C1", "C4", "C7", "C8"]));
        models.resume(&pool);
        assert!(!models.running() && models.resume_at() == Some(until), "want and early resume respect the whole-queue pause");
        assert_eq!(models.pending, paths(&["C4", "C7", "C8"]), "new distinct wants wait behind the untouched tail");
        assert_eq!(fake.jobs.load(Ordering::SeqCst), 1, "an early resume does not submit another worker");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 2, "an early resume makes no requests");

        models.resume_at = Some(unix_now());
        let before = unix_now();
        models.resume(&pool);
        assert!(models.running() && models.resume_at().is_none(), "a due timer starts the pending job and clears its pause");
        let resumed = done(&mut models, &pool);
        assert_eq!(resumed.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C4", "C7"],
            "resumption retries the paused number first and delivers the untouched successor");
        let until = models.resume_at().expect("503 pauses the queue too");
        assert!((before + 600..=unix_now() + 600).contains(&until), "503 without numeric Retry-After pauses for ten minutes");
        assert_eq!(models.pending, paths(&["C8"]), "the new pause keeps only its outstanding number");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 5, "resumption makes no repeat request for the landed model");

        models.close_board();
        models.want(&pool, paths(&["C9", "C10"]));
        assert_eq!(models.resume_at(), Some(until), "switching boards preserves the service cooldown");
        assert_eq!(models.pending, paths(&["C9", "C10"]), "only the new board's parts wait for the deadline");
        let (started, release) = fake.hold();
        models.resume_at = Some(unix_now());
        models.resume(&pool);
        started.recv_timeout(Duration::from_secs(60)).expect("the new board's first request starts");
        models.want(&pool, paths(&["C11"]));
        models.close_board();
        models.want(&pool, paths(&["C10"]));
        drop(release);
        assert!(next_result(&mut models, &pool).cancelled, "closing a board stops its active batch");
        let last = done(&mut models, &pool);
        assert_eq!(last.models.iter().map(|m| m.number.as_str()).collect::<Vec<_>>(), ["C10"],
            "an overlapping number still lands for the newly opened board");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 7, "only the held request and the open board's number were requested");
        assert_eq!(fake.peak.load(Ordering::SeqCst), 1, "a board switch keeps requests serial");
    }

    #[test]
    fn cancellation_and_submission_refusal_leave_no_later_requests() {
        use makepad_widgets::jobs::{board, JobEnd};
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let cx = Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let fake = Fake::new(example_reply);
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, Vec::new());
        assert!(models.job().is_none() && models.pending.is_empty(), "an empty want starts and queues nothing");
        let last_job = board().snapshot().last().map(|job| job.id);
        models.want(&TaskPool::closed(), paths(&["C1"]));
        assert!(board().snapshot().iter().any(|job| Some(job.id) > last_job && job.title == "Getting 3D models"
            && matches!(&job.end, JobEnd::Failed { reason, retry: true }
                if reason.contains("could not start") && reason.contains("try again"))),
            "a closed pool reports its submission failure and remedy");
        assert!(!models.running() && models.job().is_none() && models.poll(&pool).is_none(),
            "refused submissions leave no active job or queued completion");
        assert_eq!(models.pending, paths(&["C1"]), "a refused submission keeps the number available for the next run");
        assert_eq!(fake.jobs.load(Ordering::SeqCst), 0, "refused submissions never create a fetcher");

        let (started, release) = fake.hold();
        models.want(&pool, paths(&["C1", "C4"]));
        let job = models.job().expect("running run has its board id");
        started.recv_timeout(Duration::from_secs(60)).expect("first request reaches its gate");
        models.want(&pool, paths(&["C4"]));
        assert_eq!(models.job(), Some(job), "a duplicate want during a run preserves the original job");
        assert!(models.poll(&pool).is_none(), "poll drains starting progress without waiting for the held request");
        let snap = board().get(job).expect("starting job is on the board");
        assert_eq!(snap.title, "Getting 3D models", "board title names the action");
        assert_eq!(snap.stage, "C1 from the part service", "first uncached request names its source in generic terms");
        assert_eq!(snap.step, Some((1, 2)), "starting progress gives one-based step and total");
        assert_eq!(snap.fraction, Some(0.0), "first request begins at zero progress");
        models.cancel();
        assert!(models.run.as_ref().expect("cancelled run awaits completion").cancel.is_cancelled(), "cancel signals the fetch token");
        assert!(board().get(job).expect("cancelling job is on the board").cancelling, "cancel raises the board's cancelling flag");
        assert!(models.run.as_ref().unwrap().job.is_cancelled(), "cancel raises the job's cancel flag");
        drop(release);
        let result = done(&mut models, &pool);
        assert!(result.cancelled, "worker reports cancellation");
        assert!(result.models.is_empty() && result.failed.is_empty(), "cancelled request and unattempted number produce no model or failure");
        assert_eq!(result.line, "3D models: cancelled after 0 of 2 parts", "cancellation reports completed and requested totals");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 1, "cancel prevents the later number's request");
        assert_eq!(fake.jobs.load(Ordering::SeqCst), 1, "overlapping start creates no extra fetcher");
        assert!(matches!(board().get(job).unwrap().end, JobEnd::Cancelled), "cancel ends the board job as cancelled");

        let (started, release) = fake.hold();
        models.want(&pool, paths(&["C1", "C4"]));
        started.recv_timeout(Duration::from_secs(60)).expect("new token reaches a fresh request");
        let job = models.job().expect("new run has its own job id");
        assert!(board().cancel(job), "the job board accepts cancellation");
        assert!(models.run.as_ref().unwrap().cancel.is_cancelled(), "board hook signals the worker's token");
        drop(release);
        assert!(done(&mut models, &pool).cancelled, "board cancellation also reaches completion");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 2, "board cancellation also prevents later requests");

        models.want(&pool, paths(&["C4"]));
        let result = done(&mut models, &pool);
        assert!(!result.cancelled && result.models.len() == 1, "cancelled token is never reused by a later run");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 3, "fresh run makes exactly its requested download");
    }

    /// Every numbered part on the open LED demo gets its library model. Model arrival leaves
    /// the project's files and undo history alone.
    #[test]
    fn the_open_ledavr_board_gets_its_eight_library_meshes_without_an_edit() {
        use crate::elec_host::ElecHost;
        use fab_elec_parts::BodySource;
        use makepad_widgets::Event;
        let root = Scratch::new();
        let _cx = crate::cx_shared();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        // the demo plate's electronics documents, as the Electronics workspace loads them
        let demo = crate::demo_part::DEMOS.iter().find(|demo| demo.key == "ledavr").expect("the LED demo");
        let docs: Arc<fab_model::Docs> = Arc::new(demo.files.iter()
            .filter(|(name, _)| fab_elec_lang::DocKind::of_name(name).is_some())
            .map(|(name, text)| (name.to_string(), Arc::<str>::from(*text))).collect());
        let plate = fab_model::FabModel::new("plate");
        let mut host = ElecHost::start(&mut cx, 1, None, docs, Arc::default(), plate.steps().clone(), plate.logged().clone());
        let idle = |host: &mut ElecHost, cx: &mut Cx| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                host.event(cx, &Event::Signal);
                if !host.busy() && host.design().is_some() {
                    return;
                }
                assert!(Instant::now() < deadline, "the electronics engine settles");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        idle(&mut host, &mut cx);
        let missing = host.design().expect("ledavr evaluates").missing_meshes();
        let (wanted, other) = fetchable(&Lcsc, &missing);
        assert_eq!(wanted.len(), 8, "the open board asks for its eight missing models: {missing:?}");
        assert!(other.is_empty(), "every model the demo names has a fetchable part number: {other:?}");

        let pool = cx.task_pool();
        let fake = Fake::new(example_reply);
        let mut models = PartModels::with(&root.0, Arc::new(Example), fake.fetcher());
        models.want(&pool, wanted);
        let result = done(&mut models, &pool);
        assert!(result.failed.is_empty() && !result.cancelled, "every model arrives: {:?}", result.failed);
        assert_eq!(result.models.len(), 8, "the run returns all eight models");
        assert!(result.models.iter().all(|m| m.origin == Origin::Fetched), "all eight models are newly downloaded");
        assert!(result.line.is_empty(), "landing the demo's models produces no success notice");
        let keys: std::collections::BTreeSet<_> = models.library.meshes(&Example).into_iter()
            .map(|(_, file)| file.into_os_string().into_string().expect("test library path")).collect();
        assert_eq!(keys.len(), 8, "the test library holds all eight models");
        assert_eq!(fake.requests.load(Ordering::SeqCst), 8, "one synthetic request per missing number");
        let before = (host.undo_step(), host.redo_step());
        host.library_models(result.models.into_iter().map(|model| (model.path, model.key)).collect());
        idle(&mut host, &mut cx);
        assert_eq!((host.undo_step(), host.redo_step()), before, "the library refresh leaves history unchanged");
        assert!(host.take_docs().is_none(), "the host sends no document or asset changes to the project");

        let design = host.design().expect("the design after the models").clone();
        assert!(design.missing_meshes().is_empty(), "no model is missing: {:?}", design.missing_meshes());
        let mut used = std::collections::BTreeSet::new();
        for comp in design.units.iter().flat_map(|unit| unit.circuit.comps.iter()) {
            let body = comp.part.body.as_ref().unwrap_or_else(|| panic!("{}: every ledavr part has a body", comp.path));
            match &body.source {
                BodySource::Mesh(key) => {
                    assert!(keys.contains(key), "{}: its mesh is one the run fetched: {key}", comp.path);
                    used.insert(key.clone());
                }
                source => panic!("{}: expected its library mesh, got {source:?}", comp.path),
            }
        }
        assert_eq!(used.len(), 8, "the parts use all eight models");

        host.undo(&mut cx);
        idle(&mut host, &mut cx);
        assert!(host.design().expect("the design after undo").missing_meshes().is_empty(), "undo leaves the library models in place");
    }
