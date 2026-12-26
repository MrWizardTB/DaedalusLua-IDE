//! The debugger: the program runs under our Lua debugger (`lua/daedalus_debug.lua`),
//! written for Lua 5.1 to 5.5 and LuaJIT (tested on 5.1, 5.4 and LuaJIT), with nothing to install. It
//! talks over two named pipes in a folder of its own: JSON events from it, Lua tables to
//! it (see the top of that file).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use daedalus_ui::platform::env::Env;
use daedalus_ui::platform::ext::{
    Breakpoint, DebugCommand, DebugEvent, DebugLaunch, Debugger, Frame, Launch, Step, Value,
};
use serde_json::Value as Json;

const SCRIPT: &str = include_str!("../lua/daedalus_debug.lua");

/// How long the program may take to reach its first line.
const START_LIMIT: Duration = Duration::from_secs(30);

/// `<cache>/lua/daedalus_debug.lua`, written again when it changed.
pub fn script(env: &Env) -> Result<PathBuf, String> {
    let dir = env.cache.join("lua");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join("daedalus_debug.lua");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(SCRIPT) {
        std::fs::write(&file, SCRIPT).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(file)
}

/// The same run under the debugger: `lua daedalus_debug.lua FILE ARGS…`, with a folder
/// for its pipes.
pub fn launch(env: &Env, root: &Path, mut l: Launch) -> Result<DebugLaunch, String> {
    if cfg!(windows) {
        return Err("The Lua debugger needs named pipes, which this system does not have.".into());
    }
    let script = script(env)?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = env.cache.join("lua-debug").join(format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for pipe in ["events", "commands"] {
        let ok = std::process::Command::new("mkfifo")
            .arg(dir.join(pipe))
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err("mkfifo did not make the debugger's pipes.".into());
        }
    }
    let cwd = if l.dir.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        l.dir.clone()
    };
    l.args.insert(0, script.to_string_lossy().into_owned());
    l.env
        .push(("DAEDALUS_DEBUG_DIR".into(), dir.to_string_lossy().into_owned()));
    l.env
        .push(("DAEDALUS_DEBUG_CWD".into(), cwd.to_string_lossy().into_owned()));
    Ok(DebugLaunch {
        launch: l,
        debugger: Arc::new(LuaDebugger { dir }),
    })
}

pub struct LuaDebugger {
    dir: PathBuf,
}

enum In {
    Event(Json),
    Command(DebugCommand),
    /// The program's output ended: it has.
    Exited,
    /// The IDE no longer listens.
    Gone,
}

/// A Lua string literal for any text: it stays on one line.
pub fn lua_string(s: &str) -> String {
    let mut out: Vec<u8> = vec![b'"'];
    for b in s.bytes() {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b if b < 0x20 || b == 0x7f => out.extend_from_slice(format!("\\{b:03}").as_bytes()),
            // Other letters' bytes go as they are: Lua's strings are bytes.
            b => out.push(b),
        }
    }
    out.push(b'"');
    String::from_utf8(out).unwrap_or_default()
}

/// The command as the Lua side reads it.
pub fn command_line(c: &DebugCommand) -> String {
    match c {
        DebugCommand::Breakpoints(list) => breakpoints_line(list),
        DebugCommand::Resume => "{cmd=\"continue\"}".into(),
        DebugCommand::Pause => "{cmd=\"pause\"}".into(),
        DebugCommand::Step(s) => format!(
            "{{cmd=\"step\", kind=\"{}\"}}",
            match s {
                Step::Over => "over",
                Step::Into => "into",
                Step::Out => "out",
            }
        ),
        DebugCommand::Expand(r) => format!("{{cmd=\"expand\", ref={}}}", lua_string(r)),
        DebugCommand::Evaluate { frame, text } => {
            format!("{{cmd=\"eval\", frame={frame}, text={}}}", lua_string(text))
        }
    }
}

fn breakpoints_line(list: &[Breakpoint]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|b| {
            format!(
                "{{file={}, line={}, cond={}}}",
                lua_string(&b.file.to_string_lossy()),
                b.line + 1,
                lua_string(b.condition.trim())
            )
        })
        .collect();
    format!("{{cmd=\"breakpoints\", list={{{}}}}}", items.join(", "))
}

/// The pipe of commands, and how many have been sent (the number in `poke`).
struct Commands {
    pipe: std::fs::File,
    dir: PathBuf,
    sent: u64,
}

impl Commands {
    fn send(&mut self, line: &str) {
        let text = format!("{line}\n{{cmd=\"batch_end\"}}\n");
        if self.pipe.write_all(text.as_bytes()).is_err() {
            return;
        }
        self.sent += 1;
        let tmp = self.dir.join("poke.tmp");
        if std::fs::write(&tmp, self.sent.to_string()).is_ok() {
            std::fs::rename(&tmp, self.dir.join("poke")).ok();
        }
    }
}

/// Both ends of a pipe, so opening never waits for the program.
fn open_pipe(path: &Path) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn value(v: &Json) -> Value {
    Value {
        name: v["name"].as_str().unwrap_or_default().into(),
        text: v["text"].as_str().unwrap_or_default().into(),
        kind: v["kind"].as_str().unwrap_or_default().into(),
        reference: v["ref"].as_str().map(str::to_string),
    }
}

fn frames(v: &Json) -> Vec<Frame> {
    v["frames"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|f| Frame {
                    name: f["name"].as_str().unwrap_or("?").into(),
                    file: f["file"].as_str().map(PathBuf::from),
                    line: f["line"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
                    scopes: f["scopes"]
                        .as_array()
                        .map(|s| s.iter().map(value).collect())
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The reason as the Debug window shows it.
fn reason(v: &Json) -> String {
    match v["reason"].as_str().unwrap_or_default() {
        "breakpoint" => "Breakpoint".into(),
        "step" => "Step".into(),
        "pause" => "Paused".into(),
        "error" => match v["message"].as_str() {
            Some(m) if !m.is_empty() => format!("Error: {m}"),
            _ => "Error".into(),
        },
        other => other.into(),
    }
}

impl LuaDebugger {
    fn talk(
        &self,
        mut breakpoints: Vec<Breakpoint>,
        output: Receiver<String>,
        commands: Receiver<DebugCommand>,
        events: &dyn Fn(DebugEvent),
    ) -> Result<(), String> {
        let mut from = open_pipe(&self.dir.join("events"))?;
        let reading = from.try_clone().map_err(|e| e.to_string())?;
        let mut to = Commands {
            pipe: open_pipe(&self.dir.join("commands"))?,
            dir: self.dir.clone(),
            sent: 0,
        };
        let (tx, rx) = channel();
        let ev = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(reading).lines() {
                let Ok(line) = line else { return };
                let Ok(v) = serde_json::from_str::<Json>(&line) else {
                    continue;
                };
                let last = v["ev"] == "ended" || v["ev"] == "quit";
                if ev.send(In::Event(v)).is_err() || last {
                    return;
                }
            }
        });
        let ended = tx.clone();
        std::thread::spawn(move || {
            for _ in output {}
            ended.send(In::Exited).ok();
        });
        std::thread::spawn(move || {
            for c in commands {
                if tx.send(In::Command(c)).is_err() {
                    return;
                }
            }
            tx.send(In::Gone).ok();
        });
        // The program first says it is ready; it waits for the breakpoints.
        let started = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(In::Event(v)) if v["ev"] == "ready" => break,
                Ok(In::Event(v)) if v["ev"] == "ended" => {
                    events(DebugEvent::Failed("The program did not start. See the output.".into()));
                    return Ok(());
                }
                Ok(In::Command(DebugCommand::Breakpoints(b))) => breakpoints = b,
                Ok(In::Exited) => {
                    events(DebugEvent::Failed(
                        "The program ended before the debugger started. See the output.".into(),
                    ));
                    return Ok(());
                }
                Ok(In::Gone) => return Ok(()),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) if started.elapsed() < START_LIMIT => {}
                Err(_) => {
                    events(DebugEvent::Failed("The program did not reach the debugger.".into()));
                    return Ok(());
                }
            }
        }
        to.send(&breakpoints_line(&breakpoints));
        to.send("{cmd=\"run\"}");
        events(DebugEvent::Ready);
        while let Ok(m) = rx.recv() {
            match m {
                In::Event(v) => match v["ev"].as_str().unwrap_or_default() {
                    "paused" => events(DebugEvent::Paused {
                        reason: reason(&v),
                        frames: frames(&v),
                    }),
                    "children" => events(DebugEvent::Children {
                        reference: v["ref"].as_str().unwrap_or_default().into(),
                        values: v["values"]
                            .as_array()
                            .map(|a| a.iter().map(value).collect())
                            .unwrap_or_default(),
                    }),
                    "evaluated" => events(DebugEvent::Evaluated {
                        text: v["text"].as_str().unwrap_or_default().into(),
                        result: if v["ok"] == true {
                            Ok(value(&v["value"]))
                        } else {
                            Err(v["error"].as_str().unwrap_or("It could not be worked out.").into())
                        },
                    }),
                    "ended" => break,
                    _ => {}
                },
                In::Command(c) => {
                    let resumes = matches!(c, DebugCommand::Resume | DebugCommand::Step(_));
                    to.send(&command_line(&c));
                    if resumes {
                        events(DebugEvent::Resumed);
                    }
                }
                In::Exited => {
                    // What it said last may still be on its way.
                    while let Ok(In::Event(v)) = rx.recv_timeout(Duration::from_millis(200)) {
                        if v["ev"] == "ended" {
                            break;
                        }
                    }
                    break;
                }
                In::Gone => {
                    // Wake our reader, which waits on the pipe.
                    from.write_all(b"{\"ev\":\"quit\"}\n").ok();
                    return Ok(());
                }
            }
        }
        from.write_all(b"{\"ev\":\"quit\"}\n").ok();
        events(DebugEvent::Ended);
        Ok(())
    }
}

impl Debugger for LuaDebugger {
    fn run(
        &self,
        breakpoints: Vec<Breakpoint>,
        output: Receiver<String>,
        commands: Receiver<DebugCommand>,
        events: Box<dyn Fn(DebugEvent) + Send>,
    ) {
        if let Err(e) = self.talk(breakpoints, output, commands, &*events) {
            events(DebugEvent::Failed(e));
        }
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Sender;

    #[test]
    fn strings_for_lua() {
        assert_eq!(lua_string("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(lua_string("é\u{1}"), "\"é\\001\"");
        let b = vec![Breakpoint {
            file: "/p/main.lua".into(),
            line: 4,
            condition: "i == 2".into(),
        }];
        assert_eq!(
            breakpoints_line(&b),
            "{cmd=\"breakpoints\", list={{file=\"/p/main.lua\", line=5, cond=\"i == 2\"}}}"
        );
        assert_eq!(
            command_line(&DebugCommand::Step(Step::Out)),
            "{cmd=\"step\", kind=\"out\"}"
        );
    }

    /// A real run under every Lua this computer has: a breakpoint in a module, locals, a
    /// watch, a step, and the end.
    #[test]
    fn debugs_a_real_program() {
        let mut found: Vec<PathBuf> = Vec::new();
        for n in ["lua5.1", "lua5.2", "lua5.3", "lua5.4", "lua5.5", "lua", "luajit"] {
            if let Some(f) = which(n)
                && !found.iter().any(|g| g.canonicalize().ok() == f.canonicalize().ok())
            {
                found.push(f);
            }
        }
        if found.is_empty() {
            eprintln!("no Lua here: skipped");
        }
        for lua in found {
            eprintln!("debugging under {}", lua.display());
            debug_under(&lua);
        }
    }

    fn debug_under(lua: &Path) {
        let name = lua.file_name().unwrap().to_string_lossy().into_owned();
        let root = std::env::temp_dir().join(format!("daedalus-lua-debug-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("util.lua"),
            "local M = {}\nfunction M.double(n)\n  local twice = n * 2\n  return twice\nend\nreturn M\n",
        )
        .unwrap();
        std::fs::write(
            root.join("main.lua"),
            "package.path = './?.lua;' .. package.path\nlocal util = require('util')\nlocal total = 0\nfor i = 1, 3 do\n  total = total + util.double(i)\nend\nprint('total', total)\n",
        )
        .unwrap();
        let mut env = Env::default();
        env.cache = root.join("cache");
        let mut l = Launch::new(lua, &["main.lua"]);
        l.dir = root.clone();
        let d = launch(&env, &root, l).unwrap();
        let child = std::process::Command::new(&d.launch.program)
            .args(&d.launch.args)
            .envs(d.launch.env.iter().cloned())
            .current_dir(&root)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let (_out_tx, out_rx): (Sender<String>, _) = channel();
        let (cmd_tx, cmd_rx) = channel();
        let (ev_tx, ev_rx) = channel();
        let bp = vec![Breakpoint {
            file: root.join("util.lua"),
            line: 3,
            condition: "n == 2".into(),
        }];
        let debugger = d.debugger.clone();
        let t = std::thread::spawn(move || {
            debugger.run(
                bp,
                out_rx,
                cmd_rx,
                Box::new(move |e| {
                    ev_tx.send(e).ok();
                }),
            );
        });
        let next = || ev_rx.recv_timeout(Duration::from_secs(10)).expect("an event");
        assert!(matches!(next(), DebugEvent::Ready));
        let DebugEvent::Paused { reason, frames } = next() else {
            panic!("paused")
        };
        assert_eq!(reason, "Breakpoint");
        assert_eq!((frames[0].name.as_str(), frames[0].line), ("double", 3));
        assert_eq!(frames[0].file.as_deref(), Some(root.join("util.lua").as_path()));
        assert_eq!(frames[1].line, 4, "called from the loop");
        let locals = frames[0].scopes[0].reference.clone().unwrap();
        cmd_tx.send(DebugCommand::Expand(locals.clone())).unwrap();
        let DebugEvent::Children { reference, values } = next() else {
            panic!("children")
        };
        assert_eq!(reference, locals);
        let twice = values.iter().find(|v| v.name == "twice").expect("twice");
        assert_eq!((twice.text.as_str(), twice.kind.as_str()), ("4", "number"));
        cmd_tx
            .send(DebugCommand::Evaluate {
                frame: 1,
                text: "total + i".into(),
            })
            .unwrap();
        let DebugEvent::Evaluated { result, .. } = next() else {
            panic!("evaluated")
        };
        assert_eq!(result.unwrap().text, "4", "total 2 and i 2, in the caller's frame");
        cmd_tx.send(DebugCommand::Step(Step::Over)).unwrap();
        assert!(matches!(next(), DebugEvent::Resumed));
        let DebugEvent::Paused { frames, .. } = next() else {
            panic!("stepped")
        };
        // Over `return twice`, back in the caller: PUC Lua goes on to the loop's line,
        // LuaJIT stops on the line of the call again to finish its sum.
        assert_eq!(frames[0].name, "main chunk");
        assert!(matches!(frames[0].line, 3 | 4), "{name}: line {}", frames[0].line);
        cmd_tx.send(DebugCommand::Resume).unwrap();
        assert!(matches!(next(), DebugEvent::Resumed));
        assert!(matches!(next(), DebugEvent::Ended));
        let out = child.wait_with_output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("total\t12"));
        drop(cmd_tx);
        t.join().unwrap();
        std::fs::remove_dir_all(&root).ok();
    }

    fn which(name: &str) -> Option<PathBuf> {
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
    }
}
