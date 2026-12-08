//! Count user and kernel CPU across the tagged app and its external children.
//! The observer is outside this process family. Start time guards PID reuse.
use super::*;
use std::collections::BTreeMap;
pub(super) struct Cpu {
    done: Arc<AtomicBool>,
    sampler: thread::JoinHandle<Value>,
}
impl Cpu {
    pub(super) fn start(window: &Run) -> Self {
        Self::start_pid(window.child.id(), window.tag.clone())
    }

    fn start_pid(root: u32, tag: String) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let stop = done.clone();
        let sampler = thread::spawn(move || {
            let start = Instant::now();
            let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            let mut processes = BTreeMap::new();
            let mut sample = 0;
            loop {
                for (pid, name) in memory::family(root, &tag) {
                    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                        continue;
                    };
                    let Some((_, rest)) = stat.rsplit_once(')') else {
                        continue;
                    };
                    let fields = rest.split_whitespace().collect::<Vec<_>>();
                    let (Some(Ok(user)), Some(Ok(sys)), Some(birth)) = (
                        fields.get(11).map(|v| v.parse::<u64>()),
                        fields.get(12).map(|v| v.parse::<u64>()),
                        fields.get(19),
                    ) else {
                        continue;
                    };
                    let total = user + sys;
                    let entry = processes.entry(format!("{pid}.{birth}")).or_insert_with(|| json!({
                        "name":name,"firstTicks":if sample==0 {total}else{0},"firstObservedMs":start.elapsed().as_secs_f64()*1000.
                    }));
                    entry["lastTicks"] = json!(total);
                    entry["lastObservedMs"] = json!(start.elapsed().as_secs_f64() * 1000.);
                }
                sample += 1;
                if stop.load(Ordering::Acquire) {
                    break;
                }
                sleep(Duration::from_millis(100));
            }
            let cpu: u64 = processes
                .values()
                .map(|v| {
                    v["lastTicks"]
                        .as_u64()
                        .unwrap()
                        .saturating_sub(v["firstTicks"].as_u64().unwrap())
                })
                .sum();
            json!({"samples":sample,"wallMs":start.elapsed().as_secs_f64()*1000.,"cpuMs":cpu as f64*1000./ticks as f64,"ticksPerSecond":ticks,"processes":processes})
        });
        Self { done, sampler }
    }
    pub(super) fn finish(self) -> Result<Value> {
        self.done.store(true, Ordering::Release);
        self.sampler
            .join()
            .map_err(|_| "CPU sampler failed.".into())
    }
}

pub(crate) fn sample(root: u32, tag: String, duration: Duration) -> Result<Value> {
    let cpu = Cpu::start_pid(root, tag);
    sleep(duration);
    cpu.finish()
}
