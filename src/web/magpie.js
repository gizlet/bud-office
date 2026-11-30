ObjC.import('Foundation');

function clip(text, limit) {
    const characters = Array.from(text);
    return characters.length > limit ? characters.slice(0, limit).join('') : text;
}

function directories(path) {
    const names = $.NSFileManager.defaultManager.contentsOfDirectoryAtPathError(path, null);
    return names.isNil() ? [] : ObjC.deepUnwrap(names);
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
                delete result.task;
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
    const active = [];
    const sessions = new Set();
    for (const request of snapshot.active) {
        if (typeof request.session !== 'string' || !request.session || request.session.length > 128) continue;
        if (sessions.has(request.session)) continue;
        sessions.add(request.session);
        const agent = request.agent === 'claude' || request.agent === 'claude-code' ? 'claude' : 'codex';
        const model = typeof request.model === 'string' ? clip(request.model, 80) : '';
        active.push({ session: request.session, agent, model });
        if (active.length === 64) break;
    }
    const codex = active.filter(request => request.agent === 'codex' && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(request.session));
    if (codex.length) {
        const env = $.NSProcessInfo.processInfo.environment;
        const codexDir = (args && args[0]) || ObjC.unwrap(env.objectForKey('CODEX_HOME')) || `${ObjC.unwrap($.NSHomeDirectory())}/.codex`;
        const paths = rolloutPaths(`${codexDir}/sessions`, new Set(codex.map(request => request.session)));
        for (const request of codex) {
            const path = paths.get(request.session);
            if (path) Object.assign(request, readRollout(path));
        }
    }
    let body = JSON.stringify({ active });
    if ($(body).lengthOfBytesUsingEncoding($.NSUTF8StringEncoding) > 65536) {
        for (const request of active) if (request.task) request.task = clip(request.task, 160);
        body = JSON.stringify({ active });
    }
    if ($(body).lengthOfBytesUsingEncoding($.NSUTF8StringEncoding) > 65536) {
        for (const request of active) delete request.task;
        body = JSON.stringify({ active });
    }
    return body;
}
