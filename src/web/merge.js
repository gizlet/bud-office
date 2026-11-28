// Bud Office: adds or removes its hooks in an agent's JSON settings file.
// Run by the macOS setup script with osascript (JavaScript for Automation):
//   osascript -l JavaScript merge.js FILE add|remove AGENT COMMAND EVENT... -- SYNC_EVENT...
// Handlers whose command mentions ".bud-office/hook" are ours; every other
// key and hook in the file is kept as it was. A file that is not JSON is left
// alone. Before the first change the file is copied to FILE.bud-office-backup.
ObjC.import('Foundation');

const MARK = '.bud-office/hook';

function readText(path) {
    const text = $.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null);
    return text.isNil() ? null : ObjC.unwrap(text);
}

function writeText(path, text) {
    const dir = ObjC.unwrap($(path).stringByDeletingLastPathComponent);
    $.NSFileManager.defaultManager.createDirectoryAtPathWithIntermediateDirectoriesAttributesError(dir, true, $(), null);
    if (!$(text).writeToFileAtomicallyEncodingError(path, true, $.NSUTF8StringEncoding, null)) {
        throw new Error('could not write ' + path);
    }
}

function ours(handler) {
    return handler && typeof handler.command === 'string' && handler.command.indexOf(MARK) !== -1;
}

function run(argv) {
    const [file, mode, , command, ...rest] = argv;
    const split = rest.indexOf('--');
    const events = split === -1 ? rest : rest.slice(0, split);
    const syncEvents = split === -1 ? [] : rest.slice(split + 1);
    const text = readText(file);
    let config = {};
    if (text !== null && text.trim() !== '') {
        try {
            config = JSON.parse(text);
        } catch (error) {
            throw new Error(file + ' is not valid JSON, so it was left unchanged: ' + error.message);
        }
        if (config === null || typeof config !== 'object' || Array.isArray(config)) {
            throw new Error(file + ' does not hold a JSON object, so it was left unchanged');
        }
        const backup = file + '.bud-office-backup';
        if (readText(backup) === null) writeText(backup, text);
    }
    if (mode === 'remove' && (text === null || !config.hooks)) return 'unchanged';
    const hooks = config.hooks && typeof config.hooks === 'object' && !Array.isArray(config.hooks) ? config.hooks : {};
    let removed = 0;
    for (const name of Object.keys(hooks)) {
        if (!Array.isArray(hooks[name])) continue;
        hooks[name] = hooks[name]
            .map((group) => {
                if (!group || !Array.isArray(group.hooks)) return group;
                const kept = group.hooks.filter((h) => !ours(h));
                removed += group.hooks.length - kept.length;
                return Object.assign({}, group, { hooks: kept });
            })
            .filter((group) => !group || !Array.isArray(group.hooks) || group.hooks.length > 0);
        if (hooks[name].length === 0) delete hooks[name];
    }
    if (mode === 'remove' && removed === 0) return 'unchanged';
    if (mode === 'add') {
        for (const name of events) {
            const handler = { type: 'command', command: command, async: true, timeout: 10 };
            (hooks[name] = hooks[name] || []).push({ hooks: [handler] });
        }
        for (const name of syncEvents) {
            const handler = { type: 'command', command: command, timeout: 3 };
            (hooks[name] = hooks[name] || []).push({ hooks: [handler] });
        }
    }
    if (Object.keys(hooks).length > 0) config.hooks = hooks;
    else delete config.hooks;
    writeText(file, JSON.stringify(config, null, 2) + '\n');
    return 'updated ' + file;
}
