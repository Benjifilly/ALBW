#!/usr/bin/env python3
"""Zero-dependency CLI client for ALBW's localhost playtest automation bridge."""

import argparse
import json
import math
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

WORK_DIR = Path(__file__).resolve().parent.parent
DEFAULT_OUT_DIR = WORK_DIR / "target" / "tmp" / "playtest"
DEFAULT_SESSION = DEFAULT_OUT_DIR / "session.json"
ALBW_TID = "00040000000EC400"


def rpc(port: int, payload: dict, timeout: float = 125.0) -> dict:
    raw = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")
    with socket.create_connection(("127.0.0.1", port), timeout=10.0) as sock:
        sock.settimeout(timeout)
        sock.sendall(raw)
        buf = bytearray()
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            buf.extend(chunk)
            if b"\n" in chunk:
                break
    line = buf.split(b"\n", 1)[0].decode("utf-8", errors="replace").strip()
    if not line:
        raise RuntimeError(f"empty reply from 127.0.0.1:{port}")
    return json.loads(line)


def load_session(path: Path) -> dict:
    if not path.exists():
        raise SystemExit(f"No active session at {path}. Run `launch` first or pass --port.")
    return json.loads(path.read_text(encoding="utf-8"))


def save_session(path: Path, data: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def resolve_targets(args, target: str | None) -> list[tuple[str, int, dict]]:
    if args.port is not None:
        return [(target or f"port:{args.port}", args.port, {})]
    sess = load_session(Path(args.session))
    players = sess.get("players", {})
    if not target or target == "all":
        return [(name, info["port"], info) for name, info in players.items()]
    if target not in players:
        raise SystemExit(f"Unknown player '{target}'. Available: {', '.join(players.keys())}")
    return [(target, players[target]["port"], players[target])]


def detect_default_rom() -> Path | None:
    settings_toml = WORK_DIR / "user" / "settings.toml"
    if settings_toml.exists():
        text = settings_toml.read_text(encoding="utf-8", errors="ignore")
        m = re.search(r"""^\s*games\s*=\s*['"]([^'"]+)['"]""", text, re.MULTILINE)
        if m:
            folder = Path(m.group(1).replace("\\\\", "\\"))
            if folder.is_dir():
                for ext in ("*.3ds", "*.cci", "*.cxi"):
                    for cand in sorted(folder.glob(ext)):
                        if "link between worlds" in cand.name.lower() or "albw" in cand.name.lower():
                            return cand
                for ext in ("*.3ds", "*.cci", "*.cxi"):
                    found = sorted(folder.glob(ext))
                    if found:
                        return found[0]
    return None


def parse_bool(val: str) -> bool:
    low = val.strip().lower()
    if low in ("1", "true", "yes", "on"):
        return True
    if low in ("0", "false", "no", "off"):
        return False
    raise argparse.ArgumentTypeError(f"expected bool, got '{val}'")


def parse_vec(val: str, n: int, conv=float) -> list:
    parts = [p.strip() for p in val.split(",")]
    if len(parts) != n:
        raise argparse.ArgumentTypeError(f"expected {n} comma-separated values, got '{val}'")
    return [conv(p) for p in parts]


def format_status_line(name: str, st: dict) -> str:
    if not st.get("ok"):
        return f"{name}: ERROR {st.get('error')}"
    albw = st.get("albw")
    if not albw:
        return f"{name}: game={st.get('game_running')} frame={st.get('frame')} menu={st.get('menu_open')} room={st.get('in_multiplayer')}"
    pos = albw.get("pos")
    pos_s = f"({pos[0]:.2f},{pos[1]:.2f},{pos[2]:.2f})" if pos else "(none)"
    room_s = f"{albw.get('course_name')}({albw.get('course')}/{albw.get('stage')})"
    return (
        f"{name}: f={st.get('frame')} room={room_s} pos={pos_s} "
        f"hp={albw.get('health')}/{albw.get('max_health')} rup={albw.get('rupees')} "
        f"mai={albw.get('maiamai')} act={albw.get('action')} life={albw.get('life')} "
        f"in_game={albw.get('in_game')} busy={albw.get('event_busy')}/{albw.get('scene_pending')} "
        f"peers={len(st.get('peers', []))}"
    )


def scan_log_errors(log_path: Path) -> list[str]:
    if not log_path or not log_path.exists():
        return []
    hits = []
    for line in log_path.read_text(encoding="utf-8", errors="ignore").splitlines():
        if "panicked at" in line or " ERROR " in line or line.startswith("ERROR"):
            hits.append(line.strip())
    return hits[-10:]


def cmd_launch(args) -> int:
    exe = Path(args.exe) if args.exe else (WORK_DIR / "ALBW.exe")
    if not exe.exists():
        raise SystemExit(f"Missing executable: {exe}")
    rom = Path(args.rom) if args.rom else detect_default_rom()
    if rom is None or not rom.exists():
        raise SystemExit("ROM not found. Pass --rom <path-to-albw.3ds>.")

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    src_savedata = WORK_DIR / "user" / "savedata"
    src_state = Path(args.state) if args.state else None
    if src_state and not src_state.exists():
        raise SystemExit(f"State file not found: {src_state}")

    players_meta = {}
    procs = []
    for idx in range(1, args.players + 1):
        name = f"p{idx}"
        port = args.base_port + idx - 1
        sandbox = out_dir / name
        sandbox.mkdir(parents=True, exist_ok=True)
        dst_savedata = sandbox / "user" / "savedata"
        if src_savedata.is_dir() and not dst_savedata.exists():
            shutil.copytree(src_savedata, dst_savedata)
        if src_state:
            state_dst = sandbox / "states" / ALBW_TID / "1.state"
            state_dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src_state, state_dst)

        env = os.environ.copy()
        if not args.packs:
            env["FRESC_FORCE_NO_PACKS"] = "1"
        if args.prog:
            env["FRESC_PROG"] = "1"
        if args.prog_events:
            env["FRESC_PROG_EVENTS"] = "1"
        if args.wall is not None:
            env["FRESC_WALL"] = "1" if args.wall else "0"
        if args.trace_enemy:
            env["FRESC_TRACE_ENEMY"] = "1"
        if args.trace_world:
            env["FRESC_TRACE_WORLD"] = "1"
        if args.trace_prog:
            env["FRESC_TRACE_PROG"] = "1"
        if args.trace_life:
            env["FRESC_TRACE_LIFE"] = "1"
        if args.trace_wall:
            env["FRESC_TRACE_WALL"] = "1"
        for kv in args.env or []:
            if "=" not in kv:
                raise SystemExit(f"Invalid --env '{kv}', expected KEY=VAL")
            k, v = kv.split("=", 1)
            env[k] = v

        argv = [str(exe), str(rom), "--mute", "--playtest", str(port), "--data", str(sandbox)]
        if args.scale:
            argv += ["--scale", str(args.scale)]
        creationflags = 0
        if os.name == "nt":
            creationflags = subprocess.DETACHED_PROCESS | subprocess.CREATE_NEW_PROCESS_GROUP
        proc = subprocess.Popen(
            argv,
            cwd=str(WORK_DIR),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            creationflags=creationflags,
        )
        procs.append((name, port, proc))
        players_meta[name] = {
            "port": port,
            "pid": proc.pid,
            "data_dir": str(sandbox),
            "log": str(sandbox / "zakuro.log"),
        }

    deadline = time.time() + args.timeout
    ready = {}
    while len(ready) < len(procs) and time.time() < deadline:
        for name, port, proc in procs:
            if name in ready:
                continue
            if proc.poll() is not None:
                raise SystemExit(f"{name} exited early with code {proc.returncode}")
            try:
                res = rpc(port, {"cmd": "ping"}, timeout=2.0)
                if res.get("ok"):
                    ready[name] = res
            except OSError:
                pass
        if len(ready) < len(procs):
            time.sleep(0.2)

    if len(ready) < len(procs):
        missing = [n for n, _, _ in procs if n not in ready]
        raise SystemExit(f"Timed out waiting for playtest bridge on: {', '.join(missing)}")

    session = {
        "work_dir": str(WORK_DIR),
        "out_dir": str(out_dir),
        "rom": str(rom),
        "room_port": args.room_port,
        "players": players_meta,
    }
    save_session(Path(args.session), session)

    colours = ["green", "blue", "red", "purple"]
    for idx, (name, port, _) in enumerate(procs):
        rpc(port, {"cmd": "set_colour", "colour": colours[idx % len(colours)], "solo_tunic": True})

    if src_state:
        for _, port, _ in procs:
            rpc(port, {"cmd": "wait_frames", "frames": 15})
            res = rpc(port, {"cmd": "load_state", "slot": 1})
            if not res.get("ok"):
                raise SystemExit(f"load_state failed: {res}")
            rpc(port, {"cmd": "wait_until", "condition": "in_game", "timeout_frames": 300})
    elif args.enter_save:
        enter_save_ports([port for _, port, _ in procs], slot=args.save_slot, max_steps=40)

    room_addr = None
    if args.host and len(procs) >= 1:
        host_res = rpc(procs[0][1], {"cmd": "room", "action": "host", "port": args.room_port, "name": "Playtest"})
        if not host_res.get("ok"):
            raise SystemExit(f"host room failed: {host_res}")
        room_addr = host_res["address"]
        for _, port, _ in procs[1:]:
            join_res = rpc(port, {"cmd": "room", "action": "join", "address": room_addr})
            if not join_res.get("ok"):
                raise SystemExit(f"join room failed: {join_res}")
        if len(procs) > 1:
            rpc(procs[0][1], {"cmd": "wait_until", "condition": "room_peers", "min_peers": len(procs) - 1, "timeout_frames": 300})

    summary = {"ok": True, "session": str(Path(args.session)), "room": room_addr, "players": players_meta}
    print(json.dumps(summary, indent=2), flush=True)
    if args.stay_open:
        try:
            while any(proc.poll() is None for _, _, proc in procs):
                time.sleep(0.5)
        except KeyboardInterrupt:
            for _, port, _ in procs:
                try:
                    rpc(port, {"cmd": "quit"}, timeout=2.0)
                except OSError:
                    pass
    return 0


def enter_save_ports(ports: list[int], slot: int = 0, max_steps: int = 40) -> dict[int, bool]:
    done = {p: False for p in ports}
    slot_moved = {p: (slot == 0) for p in ports}
    for step in range(max_steps):
        pending = []
        for p in ports:
            if done[p]:
                continue
            st = rpc(p, {"cmd": "state"})
            if (st.get("albw") or {}).get("in_game"):
                done[p] = True
            else:
                pending.append(p)
        if not pending:
            break
        for p in pending:
            if step >= 3 and not slot_moved[p]:
                for _ in range(slot):
                    rpc(p, {"cmd": "input", "buttons": ["DOWN"], "frames": 6, "wait": True})
                    rpc(p, {"cmd": "wait_frames", "frames": 8})
                slot_moved[p] = True
            rpc(p, {"cmd": "input", "buttons": ["A"], "frames": 8, "wait": False})
        rpc(pending[0], {"cmd": "wait_frames", "frames": 45})
    return done


def cmd_enter_save(args) -> int:
    targets = resolve_targets(args, args.player)
    res = enter_save_ports([port for _, port, _ in targets], slot=args.slot, max_steps=args.max_steps)
    out = {name: res[port] for name, port, _ in targets}
    print(json.dumps({"ok": all(out.values()), "in_game": out}))
    return 0 if all(out.values()) else 1


def cmd_status(args) -> int:
    results = {}
    for name, port, _ in resolve_targets(args, args.player):
        results[name] = rpc(port, {"cmd": "state"})
    if args.json:
        print(json.dumps(results, indent=2 if args.pretty else None))
    else:
        for name, st in results.items():
            print(format_status_line(name, st))
    return 0


def cmd_probe(args) -> int:
    include = [x.strip() for x in args.only.split(",") if x.strip()] if args.only else None
    results = {}
    for name, port, _ in resolve_targets(args, args.player):
        payload = {"cmd": "probe"}
        if include:
            payload["include"] = include
        results[name] = rpc(port, payload)
    print(json.dumps(results, indent=2 if args.pretty else None))
    return 0


def cmd_compare(args) -> int:
    targets = resolve_targets(args, "all")
    states = {}
    probes = {}
    log_errors = {}
    for name, port, info in targets:
        states[name] = rpc(port, {"cmd": "state"})
        probes[name] = rpc(port, {"cmd": "probe", "include": ["enemies", "world", "prog", "coop"]})
        log_errors[name] = scan_log_errors(Path(info["log"])) if info.get("log") else []

    issues = []
    rooms = {}
    rupees = {}
    hearts = {}
    maiamai = {}
    error_counters = {}
    for name, st in states.items():
        albw = st.get("albw") or {}
        rooms[name] = (albw.get("course"), albw.get("stage")) if albw.get("in_game") else None
        rupees[name] = albw.get("rupees")
        hearts[name] = (albw.get("health"), albw.get("max_health"))
        maiamai[name] = albw.get("maiamai")
        pr = probes[name]
        enm_c = (pr.get("enemies") or {}).get("counters") or {}
        wld_c = (pr.get("world") or {}).get("counters") or {}
        prg_c = (pr.get("prog") or {}).get("counters") or {}
        coop_v = pr.get("coop") or {}
        efx_st = coop_v.get("efx_bank_status", 0)
        error_counters[name] = {
            "enemy_failed": enm_c.get("failed", 0),
            "world_failed": wld_c.get("failed", 0),
            "prog_failed": prg_c.get("failed", 0),
            "efx_bank_status": hex(efx_st),
        }
        if enm_c.get("failed", 0) > 0:
            issues.append(f"{name}: enemy.failed={enm_c['failed']}")
        if wld_c.get("failed", 0) > 0:
            issues.append(f"{name}: world.failed={wld_c['failed']}")
        if prg_c.get("failed", 0) > 0:
            issues.append(f"{name}: prog.failed={prg_c['failed']}")
        if efx_st >= 0xE000:
            issues.append(f"{name}: efx_bank_status={hex(efx_st)}")
        if log_errors[name]:
            issues.append(f"{name}: {len(log_errors[name])} log errors")

    unique_rooms = {r for r in rooms.values() if r is not None}
    same_room = len(unique_rooms) == 1 and all(r is not None for r in rooms.values())

    names = list(states.keys())
    if len(names) >= 2 and len({v for v in rupees.values() if v is not None}) > 1:
        issues.append(f"rupee mismatch: {rupees}")

    enemy_diff = {}
    if same_room and len(names) >= 2:
        by_player = {
            n: {a["key"]: a for a in ((probes[n].get("enemies") or {}).get("actors") or [])}
            for n in names
        }
        all_keys = sorted({k for m in by_player.values() for k in m.keys()})
        missing = []
        hp_diffs = []
        pos_outliers = []
        max_pos_delta = 0.0
        for key in all_keys:
            present = [n for n in names if key in by_player[n]]
            if len(present) != len(names):
                missing.append({"key": key, "present_on": present})
                continue
            hps = {n: by_player[n][key]["hp"] for n in names}
            if len(set(hps.values())) > 1:
                hp_diffs.append({"key": key, "hp": hps})
            base_pos = by_player[names[0]][key]["pos"]
            for other in names[1:]:
                p = by_player[other][key]["pos"]
                d = math.sqrt(sum((base_pos[i] - p[i]) ** 2 for i in range(3)))
                if d > max_pos_delta:
                    max_pos_delta = d
                if d > args.pos_threshold:
                    pos_outliers.append({
                        "key": key,
                        "delta": round(d, 3),
                        names[0]: [round(x, 2) for x in base_pos],
                        other: [round(x, 2) for x in p],
                        "modes": {n: by_player[n][key].get("mode") for n in names},
                        "active": {n: by_player[n][key].get("active") for n in names},
                    })
        if missing:
            issues.append(f"{len(missing)} enemy key(s) missing on a peer")
        if hp_diffs:
            issues.append(f"{len(hp_diffs)} enemy HP mismatch(es)")
        if pos_outliers:
            issues.append(f"{len(pos_outliers)} enemy pos outlier(s) > {args.pos_threshold}u (max {max_pos_delta:.2f}u)")
        enemy_diff = {
            "total_keys": len(all_keys),
            "max_pos_delta": round(max_pos_delta, 3),
            "missing": missing,
            "hp_diffs": hp_diffs,
            "pos_outliers": pos_outliers,
        }

    report = {
        "ok": True,
        "clean": len(issues) == 0,
        "same_room": same_room,
        "rooms": {k: list(v) if v else None for k, v in rooms.items()},
        "rupees": rupees,
        "hearts": {k: list(v) for k, v in hearts.items()},
        "maiamai": maiamai,
        "enemy_diff": enemy_diff,
        "error_counters": error_counters,
        "log_errors": {k: v for k, v in log_errors.items() if v},
        "issues": issues,
    }
    print(json.dumps(report, indent=2))
    return 0 if report["clean"] or not args.strict else 1


def send_single(args, player: str, payload: dict) -> int:
    targets = resolve_targets(args, player)
    out = {}
    for name, port, _ in targets:
        out[name] = rpc(port, payload)
    result = next(iter(out.values())) if len(out) == 1 else out
    print(json.dumps(result, indent=2 if getattr(args, "pretty", False) else None))
    if len(out) == 1 and not result.get("ok"):
        return 1
    return 0


def cmd_input(args) -> int:
    buttons = [b.strip() for b in args.buttons.split(",") if b.strip()] if args.buttons else []
    payload = {
        "cmd": "input",
        "buttons": buttons,
        "frames": args.frames,
        "wait": not args.no_wait,
    }
    if args.circle:
        payload["circle"] = parse_vec(args.circle, 2, float)
    if args.c_stick:
        payload["c_stick"] = parse_vec(args.c_stick, 2, float)
    if args.touch:
        payload["touch"] = parse_vec(args.touch, 2, int)
    return send_single(args, args.player, payload)


def cmd_input_seq(args) -> int:
    steps = json.loads(args.steps_json)
    return send_single(args, args.player, {"cmd": "input_seq", "steps": steps, "wait": not args.no_wait})


def cmd_walk_to(args) -> int:
    payload = {
        "cmd": "walk_to",
        "x": args.x,
        "z": args.z,
        "tolerance": args.tol,
        "max_frames": args.max_frames,
    }
    if args.buttons:
        payload["buttons"] = [b.strip() for b in args.buttons.split(",") if b.strip()]
    return send_single(args, args.player, payload)


def cmd_warp(args) -> int:
    payload = {
        "cmd": "warp",
        "course": args.course,
        "stage": args.stage,
        "entrance": args.entrance,
        "wait": not args.no_wait,
        "timeout_frames": args.timeout,
    }
    if args.pos:
        payload["pos"] = parse_vec(args.pos, 3, float)
    return send_single(args, args.player, payload)


def cmd_join_peer(args) -> int:
    _, target_port, _ = resolve_targets(args, args.target)[0]
    st = rpc(target_port, {"cmd": "state"})
    albw = st.get("albw") or {}
    if not albw.get("in_game"):
        raise SystemExit(f"Target {args.target} is not in game")
    payload = {
        "cmd": "warp",
        "course": albw["course"],
        "stage": albw["stage"],
        "entrance": albw["entrance"],
        "pos": albw.get("pos"),
        "wait": True,
        "timeout_frames": args.timeout,
    }
    return send_single(args, args.player, payload)


def cmd_room(args) -> int:
    payload = {"cmd": "room", "action": args.action}
    if args.addr:
        payload["address"] = args.addr
    if args.room_port is not None:
        payload["port"] = args.room_port
    if args.name:
        payload["name"] = args.name
    if args.password is not None:
        payload["password"] = args.password
    return send_single(args, args.player, payload)


def cmd_load_state(args) -> int:
    if args.target.isdigit():
        return send_single(args, args.player, {"cmd": "load_state", "slot": int(args.target)})
    return send_single(args, args.player, {"cmd": "load_state_file", "path": str(Path(args.target).resolve())})


def cmd_save_state(args) -> int:
    return send_single(args, args.player, {"cmd": "save_state", "slot": args.slot})


def cmd_set_health(args) -> int:
    return send_single(args, args.player, {"cmd": "set_health", "quarters": args.quarters})


def cmd_set_item(args) -> int:
    return send_single(args, args.player, {"cmd": "set_item_slot", "slot": args.slot, "level": args.level})


def cmd_set_rupees(args) -> int:
    return send_single(args, args.player, {"cmd": "set_rupees", "rupees": args.rupees})


def cmd_set_colour(args) -> int:
    payload = {"cmd": "set_colour", "colour": args.colour}
    if args.solo is not None:
        payload["solo_tunic"] = args.solo
    return send_single(args, args.player, payload)


def cmd_set_menu(args) -> int:
    payload = {"cmd": "set_menu"}
    for key in ("pause", "settings", "multiplayer", "coop_debug", "close_all"):
        v = getattr(args, key)
        if v is not None:
            payload[key] = v
    if args.tab:
        payload["settings_tab"] = args.tab
    return send_single(args, args.player, payload)


def cmd_set_debug(args) -> int:
    payload = {"cmd": "set_debug"}
    for arg_k, cmd_k in (
        ("enemy", "trace_enemy"),
        ("world", "trace_world"),
        ("prog", "trace_prog"),
        ("anim", "trace_anim"),
        ("efx", "trace_efx"),
        ("no_held", "no_held"),
    ):
        v = getattr(args, arg_k)
        if v is not None:
            payload[cmd_k] = v
    return send_single(args, args.player, payload)


def cmd_screenshot(args) -> int:
    out_path = str(Path(args.out).resolve())
    return send_single(args, args.player, {"cmd": "screenshot", "path": out_path, "screen": args.screen})


def cmd_wait(args) -> int:
    return send_single(args, args.player, {"cmd": "wait_frames", "frames": args.frames})


def cmd_wait_until(args) -> int:
    payload = {"cmd": "wait_until", "condition": args.condition, "timeout_frames": args.timeout}
    if args.course is not None:
        payload["course"] = args.course
    if args.stage is not None:
        payload["stage"] = args.stage
    if args.min_peers is not None:
        payload["min_peers"] = args.min_peers
    return send_single(args, args.player, payload)


def cmd_read_mem(args) -> int:
    addr = int(args.addr, 0)
    return send_single(args, args.player, {"cmd": "read_mem", "addr": addr, "len": args.len})


def cmd_raw(args) -> int:
    payload = json.loads(args.json)
    return send_single(args, args.player, payload)


def cmd_stop(args) -> int:
    sess_path = Path(args.session)
    if args.port is not None:
        res = rpc(args.port, {"cmd": "quit"})
        print(json.dumps(res))
        return 0
    if not sess_path.exists():
        print(json.dumps({"ok": True, "stopped": []}))
        return 0
    sess = load_session(sess_path)
    stopped = []
    for name, info in sess.get("players", {}).items():
        try:
            rpc(info["port"], {"cmd": "quit"}, timeout=3.0)
            stopped.append(name)
        except OSError:
            pass
    sess_path.unlink(missing_ok=True)
    print(json.dumps({"ok": True, "stopped": stopped}))
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="playtest.py", description="ALBW pilotable playtest CLI")
    p.add_argument("--session", default=str(DEFAULT_SESSION), help="Path to session.json")
    p.add_argument("--port", type=int, default=None, help="Talk directly to a single 127.0.0.1:<port>")
    p.add_argument("--pretty", action="store_true", help="Pretty-print JSON output")
    sub = p.add_subparsers(dest="command", required=True)

    sp = sub.add_parser("launch", help="Launch 1-4 isolated playtest instances")
    sp.add_argument("--players", type=int, default=2)
    sp.add_argument("--rom", default=None)
    sp.add_argument("--exe", default=None)
    sp.add_argument("--state", default=None, help="Copy and auto-load this .state file into slot 1")
    sp.add_argument("--host", action="store_true", help="Auto-host room on p1 and join p2..pN")
    sp.add_argument("--room-port", type=int, default=24899)
    sp.add_argument("--base-port", type=int, default=24901)
    sp.add_argument("--out-dir", default=str(DEFAULT_OUT_DIR))
    sp.add_argument("--scale", type=int, default=None)
    sp.add_argument("--packs", action="store_true", help="Allow HD texture packs (disabled by default for fast boot)")
    sp.add_argument("--enter-save", action="store_true", help="Press A through title/file select until in_game")
    sp.add_argument("--save-slot", type=int, default=0, choices=[0, 1, 2])
    sp.add_argument("--stay-open", action="store_true", help="Stay alive until instances quit (for background daemon launch)")
    sp.add_argument("--timeout", type=float, default=30.0)
    sp.add_argument("--prog", action="store_true")
    sp.add_argument("--prog-events", action="store_true")
    sp.add_argument("--wall", type=parse_bool, default=None)
    sp.add_argument("--trace-enemy", action="store_true")
    sp.add_argument("--trace-world", action="store_true")
    sp.add_argument("--trace-prog", action="store_true")
    sp.add_argument("--trace-life", action="store_true")
    sp.add_argument("--trace-wall", action="store_true")
    sp.add_argument("--env", action="append", default=[])
    sp.set_defaults(func=cmd_launch)

    sp = sub.add_parser("status", help="Compact status for one or all players")
    sp.add_argument("player", nargs="?", default="all")
    sp.add_argument("--json", action="store_true")
    sp.set_defaults(func=cmd_status)

    sp = sub.add_parser("enter-save", help="Advance title screen and file select into gameplay")
    sp.add_argument("player", nargs="?", default="all")
    sp.add_argument("--slot", type=int, default=0, choices=[0, 1, 2])
    sp.add_argument("--max-steps", type=int, default=40)
    sp.set_defaults(func=cmd_enter_save)

    sp = sub.add_parser("probe", help="Detailed subsystem probes (enemies/world/prog/coop/wall)")
    sp.add_argument("player", nargs="?", default="all")
    sp.add_argument("--only", default=None, help="Comma-separated subset: enemies,world,prog,coop,wall")
    sp.set_defaults(func=cmd_probe)

    sp = sub.add_parser("compare", help="Diff live sync state, enemies, counters, and logs across players")
    sp.add_argument("--pos-threshold", type=float, default=1.5)
    sp.add_argument("--strict", action="store_true", help="Exit 1 if any issue is found")
    sp.set_defaults(func=cmd_compare)

    sp = sub.add_parser("input", help="Inject buttons/circle pad/touch for N frames")
    sp.add_argument("player")
    sp.add_argument("--buttons", default="")
    sp.add_argument("--circle", default=None, help="x,y in [-1,1]")
    sp.add_argument("--c-stick", default=None, help="x,y in [-1,1]")
    sp.add_argument("--touch", default=None, help="x,y in [0..319,0..239]")
    sp.add_argument("--frames", type=int, default=10)
    sp.add_argument("--no-wait", action="store_true")
    sp.set_defaults(func=cmd_input)

    sp = sub.add_parser("input-seq", help="Inject JSON array of input steps")
    sp.add_argument("player")
    sp.add_argument("steps_json")
    sp.add_argument("--no-wait", action="store_true")
    sp.set_defaults(func=cmd_input_seq)

    sp = sub.add_parser("clear-input", help="Cancel active virtual input or walk_to")
    sp.add_argument("player")
    sp.set_defaults(func=lambda a: send_single(a, a.player, {"cmd": "clear_input"}))

    sp = sub.add_parser("walk-to", help="Auto-steer Link to world (x, z) using RAM feedback")
    sp.add_argument("player")
    sp.add_argument("x", type=float)
    sp.add_argument("z", type=float)
    sp.add_argument("--tol", type=float, default=0.6)
    sp.add_argument("--max-frames", type=int, default=240)
    sp.add_argument("--buttons", default="")
    sp.set_defaults(func=cmd_walk_to)

    sp = sub.add_parser("warp", help="Warp Link to (course, stage, entrance[, pos])")
    sp.add_argument("player")
    sp.add_argument("course", type=int)
    sp.add_argument("stage", type=int)
    sp.add_argument("entrance", nargs="?", type=int, default=0)
    sp.add_argument("--pos", default=None, help="x,y,z")
    sp.add_argument("--no-wait", action="store_true")
    sp.add_argument("--timeout", type=int, default=600)
    sp.set_defaults(func=cmd_warp)

    sp = sub.add_parser("join-peer", help="Warp player directly to another player's room and position")
    sp.add_argument("player")
    sp.add_argument("target")
    sp.add_argument("--timeout", type=int, default=600)
    sp.set_defaults(func=cmd_join_peer)

    sp = sub.add_parser("room", help="Host, join, or leave a co-op room")
    sp.add_argument("player")
    sp.add_argument("action", choices=["host", "join", "leave"])
    sp.add_argument("--addr", default=None)
    sp.add_argument("--room-port", type=int, default=None)
    sp.add_argument("--name", default=None)
    sp.add_argument("--password", default=None)
    sp.set_defaults(func=cmd_room)

    sp = sub.add_parser("load-state", help="Load save state slot (1-9) or .state file path")
    sp.add_argument("player")
    sp.add_argument("target")
    sp.set_defaults(func=cmd_load_state)

    sp = sub.add_parser("save-state", help="Save state to slot (1-9)")
    sp.add_argument("player")
    sp.add_argument("slot", type=int)
    sp.set_defaults(func=cmd_save_state)

    sp = sub.add_parser("set-health", help="Set Link's health in quarters (in RAM only)")
    sp.add_argument("player")
    sp.add_argument("quarters", type=int)
    sp.set_defaults(func=cmd_set_health)

    sp = sub.add_parser("set-item", help="Set inventory slot level (0..44) in RAM only")
    sp.add_argument("player")
    sp.add_argument("slot", type=int)
    sp.add_argument("level", type=int)
    sp.set_defaults(func=cmd_set_item)

    sp = sub.add_parser("set-rupees", help="Set Link's rupees in RAM only")
    sp.add_argument("player")
    sp.add_argument("rupees", type=int)
    sp.set_defaults(func=cmd_set_rupees)

    sp = sub.add_parser("set-colour", help="Set Link tunic colour (in RAM only)")
    sp.add_argument("player")
    sp.add_argument("colour")
    sp.add_argument("--solo", type=parse_bool, default=None)
    sp.set_defaults(func=cmd_set_colour)

    sp = sub.add_parser("set-menu", help="Toggle pause/settings/multiplayer/coop_debug menus")
    sp.add_argument("player")
    sp.add_argument("--pause", type=parse_bool, default=None)
    sp.add_argument("--settings", type=parse_bool, default=None)
    sp.add_argument("--tab", default=None)
    sp.add_argument("--multiplayer", type=parse_bool, default=None)
    sp.add_argument("--coop-debug", type=parse_bool, default=None)
    sp.add_argument("--close-all", action="store_const", const=True, default=None)
    sp.set_defaults(func=cmd_set_menu)

    sp = sub.add_parser("set-debug", help="Toggle live trace flags")
    sp.add_argument("player")
    sp.add_argument("--enemy", type=parse_bool, default=None)
    sp.add_argument("--world", type=parse_bool, default=None)
    sp.add_argument("--prog", type=parse_bool, default=None)
    sp.add_argument("--anim", type=parse_bool, default=None)
    sp.add_argument("--efx", type=parse_bool, default=None)
    sp.add_argument("--no-held", type=parse_bool, default=None)
    sp.set_defaults(func=cmd_set_debug)

    sp = sub.add_parser("screenshot", help="Capture upright PNG directly from ALBW framebuffer")
    sp.add_argument("player")
    sp.add_argument("out")
    sp.add_argument("--screen", choices=["top", "bottom", "both"], default="both")
    sp.set_defaults(func=cmd_screenshot)

    sp = sub.add_parser("wait", help="Wait N emulated frames")
    sp.add_argument("player")
    sp.add_argument("frames", type=int)
    sp.set_defaults(func=cmd_wait)

    sp = sub.add_parser("wait-until", help="Wait until in_game/scene_ready/idle/room/room_peers/warp_done")
    sp.add_argument("player")
    sp.add_argument("condition", choices=["in_game", "scene_ready", "idle", "room", "room_peers", "warp_done"])
    sp.add_argument("--course", type=int, default=None)
    sp.add_argument("--stage", type=int, default=None)
    sp.add_argument("--min-peers", type=int, default=None)
    sp.add_argument("--timeout", type=int, default=600)
    sp.set_defaults(func=cmd_wait_until)

    sp = sub.add_parser("read-mem", help="Read up to 1024 bytes of guest RAM as hex")
    sp.add_argument("player")
    sp.add_argument("addr")
    sp.add_argument("len", type=int)
    sp.set_defaults(func=cmd_read_mem)

    sp = sub.add_parser("raw", help="Send raw JSON command")
    sp.add_argument("player")
    sp.add_argument("json")
    sp.set_defaults(func=cmd_raw)

    sp = sub.add_parser("stop", help="Gracefully stop all playtest instances")
    sp.set_defaults(func=cmd_stop)

    return p


def normalize_argv(argv: list[str]) -> list[str]:
    out = []
    i = 0
    vec_flags = {"--circle", "--c-stick", "--pos"}
    while i < len(argv):
        tok = argv[i]
        if tok in vec_flags and i + 1 < len(argv) and argv[i + 1].startswith("-"):
            out.append(f"{tok}={argv[i + 1]}")
            i += 2
            continue
        out.append(tok)
        i += 1
    return out


def main() -> int:
    parser = build_parser()
    args = parser.parse_args(normalize_argv(sys.argv[1:]))
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
