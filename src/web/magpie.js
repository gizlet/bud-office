ObjC.import('Foundation');

const UUID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
// Sessions seen with requests in flight are reported this long afterwards,
// so the handheld can tell a tool running between requests from a finished turn.
const REMEMBER = 30 * 60 * 1000;
const MAX_BODY = 65536;

function clip(text, limit) {
    const characters = Array.from(text);
    return characters.length > limit ? characters.slice(0, limit).join('') : text;
}

function directories(path) {
    const names = $.NSFileManager.defaultManager.contentsOfDirectoryAtPathError(path, null);
    return names.isNil() ? [] : ObjC.deepUnwrap(names);
}

function fileSize(path) {
    const attributes = $.NSFileManager.defaultManager.attributesOfItemAtPathError(path, null);
    return attributes.isNil() ? null : Number(attributes.fileSize);
}

function loadState(path) {
    if (!path) return {};
    const text = $.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null);
    if (text.isNil()) return {};
    try {
        const state = JSON.parse(ObjC.unwrap(text));
        return state && state.sessions && typeof state.sessions === 'object' ? state.sessions : {};
    } catch {
        return {};
    }
}

function saveState(path, sessions) {
    if (path) $(JSON.stringify({ sessions })).writeToFileAtomicallyEncodingError(path, true, $.NSUTF8StringEncoding, null);
}

// A tail that no longer reaches back to the turn's start keeps what was known
// about that turn; a tail that starts another turn replaces it.
function carry(previous, fresh) {
    if (!previous || !previous.turn || (fresh.turn && fresh.turn !== previous.turn)) return fresh;
    return Object.assign({}, previous, fresh, { turn: previous.turn });
}

function rolloutPaths(root, sessions) {
    const found = new Map();
    for (const year of directories(root).filter(name => /^\d{4}$/.test(name)).sort().reverse()) {
        const yearPath = `${root}/${year}`;
        for (const month of directories(yearPath).filter(name => /^\d{2}$/.test(name)).sort().reverse()) {
            const monthPath = `${yearPath}/${month}`;
            for (const day of directories(monthPath).filter(name => /^\d{2}$/.test(name)).sort().reverse()) {
                const dayPath = `${monthPath}/${day}`;
                for (const name of directories(dayPath)) {
                    const match = /^rollout-.*-([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\.jsonl$/i.exec(name);
                    if (match && sessions.has(match[1]) && !found.has(match[1])) found.set(match[1], `${dayPath}/${name}`);
                }
                if (found.size === sessions.size) return found;
            }
        }
    }
    return found;
}

function readRollout(path) {
    const file = $.NSFileHandle.fileHandleForReadingAtPath(path);
    if (file.isNil()) return {};
    try {
        const end = Number(file.seekToEndOfFile);
        const start = Math.max(0, end - 4194304);
        file.seekToFileOffset(start);
        let data = file.readDataOfLength(end - start);
        const newline = $('\n').dataUsingEncoding($.NSUTF8StringEncoding);
        const find = (options) => Number(data.rangeOfDataOptionsRange(newline, options, $.NSMakeRange(0, Number(data.length))).location);
        const slice = (from, to) => data.subdataWithRange($.NSMakeRange(from, to - from));
        if (start) {
            const first = find(0);
            if (!(first < Number(data.length))) return {};
            data = slice(first + 1, Number(data.length));
        }
        const last = find($.NSDataSearchBackwards);
        if (!(last < Number(data.length))) return {};
        data = slice(0, last + 1);
        const text = ObjC.unwrap($.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding));
        if (typeof text !== 'string') return {};
        const lines = text.split('\n');
        const result = {};
        for (const line of lines) {
            if (!line.startsWith('{') || !line.includes('"payload"')) continue;
            let entry;
            try { entry = JSON.parse(line); } catch { continue; }
            const payload = entry.payload;
            if (!payload || typeof payload !== 'object') continue;
            if (entry.type === 'session_meta' || entry.type === 'turn_context') {
                if (typeof payload.cwd === 'string') result.project = payload.cwd.split(/[\\/]/).filter(Boolean).pop();
            }
            if (entry.type === 'event_msg' && payload.type === 'task_started') {
                result.turn = payload.turn_id || (payload.turn_attribution && payload.turn_attribution.turn_id);
                result.done = false;
                delete result.aborted;
                delete result.reply;
                delete result.task;
            }
            if (entry.type === 'event_msg' && (payload.type === 'task_complete' || payload.type === 'turn_aborted')) {
                const turn = payload.turn_id || (payload.turn_attribution && payload.turn_attribution.turn_id);
                if (!turn || !result.turn || turn === result.turn) {
                    result.turn = result.turn || turn;
                    result.done = true;
                    result.aborted = payload.type === 'turn_aborted';
                    const reply = typeof payload.last_agent_message === 'string' ? payload.last_agent_message.trim() : '';
                    if (reply) result.reply = clip(reply, 300);
                }
            }
            if (entry.type === 'event_msg' && payload.type === 'user_message' && typeof payload.message === 'string') {
                result.task = clip(payload.message.trim(), 600);
            }
            if (entry.type === 'response_item' && payload.type === 'message' && payload.role === 'user') {
                const task = (payload.content || [])
                    .filter(item => item.type === 'input_text' && typeof item.text === 'string')
                    .map(item => item.text.trim())
                    .filter(text => text && !/^<(?:environment_context|user_action|system-reminder|subagent_notification)\b/.test(text)
                        && !text.startsWith('# AGENTS.md instructions'))
                    .join('\n');
                if (task) result.task = clip(task, 600);
            }
        }
        return result;
    } finally {
        file.closeFile;
    }
}

function run(args) {
    const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
    const json = $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding);
    const snapshot = JSON.parse(ObjC.unwrap(json));
    const env = $.NSProcessInfo.processInfo.environment;
    const codexDir = (args && args[0]) || ObjC.unwrap(env.objectForKey('CODEX_HOME')) || `${ObjC.unwrap($.NSHomeDirectory())}/.codex`;
    const statePath = (args && args[1]) || '';
    const now = Date.now();
    const known = loadState(statePath);
    const active = [];
    const sessions = new Set();
    for (const request of snapshot.active) {
        if (typeof request.session !== 'string' || !request.session || request.session.length > 128) continue;
        if (sessions.has(request.session) || request.session === '__proto__') continue;
        sessions.add(request.session);
        const agent = request.agent === 'claude' || request.agent === 'claude-code' ? 'claude' : 'codex';
        const model = typeof request.model === 'string' ? clip(request.model, 80) : '';
        active.push({ session: request.session, agent, model });
        known[request.session] = Object.assign(known[request.session] || {}, { agent, seen: now });
        if (active.length === 64) break;
    }
    const ids = Object.keys(known)
        .filter(id => known[id] && typeof known[id].seen === 'number' && now - known[id].seen < REMEMBER)
        .sort((a, b) => known[b].seen - known[a].seen)
        .slice(0, 64);
    const kept = {};
    for (const id of ids) kept[id] = known[id];
    // Rollouts are found once and read again only when they grow.
    const codex = ids.filter(id => kept[id].agent === 'codex' && UUID.test(id));
    const missing = new Set(codex.filter(id => !kept[id].path || fileSize(kept[id].path) === null));
    const paths = missing.size ? rolloutPaths(`${codexDir}/sessions`, missing) : new Map();
    for (const id of codex) {
        const entry = kept[id];
        if (missing.has(id)) {
            entry.path = paths.get(id);
            delete entry.size;
            delete entry.info;
        }
        if (!entry.path) continue;
        const size = fileSize(entry.path);
        if (size !== entry.size) {
            entry.size = size;
            entry.info = carry(entry.info, readRollout(entry.path));
        }
    }
    saveState(statePath, kept);
    for (const request of active) Object.assign(request, kept[request.session].info || {});
    const recent = ids
        .filter(id => !sessions.has(id) && kept[id].info && kept[id].info.turn)
        .slice(0, 32)
        .map(id => Object.assign({ session: id, agent: kept[id].agent }, kept[id].info));
    const everyone = [...active, ...recent];
    const encode = () => JSON.stringify({ active, recent });
    const fits = body => Number($(body).lengthOfBytesUsingEncoding($.NSUTF8StringEncoding)) <= MAX_BODY;
    let body = encode();
    if (!fits(body)) {
        for (const request of everyone) {
            if (request.task) request.task = clip(request.task, 160);
            if (request.reply) request.reply = clip(request.reply, 160);
        }
        body = encode();
    }
    if (!fits(body)) {
        for (const request of everyone) {
            delete request.task;
            delete request.reply;
        }
        body = encode();
    }
    return body;
}
