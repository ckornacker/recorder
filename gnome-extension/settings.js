import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

export function profileLabel(profile) {
    return `${profile.title} · ${(profile.bytes / 1e9).toFixed(2)} GB`;
}

export function executable() {
    return GLib.build_filenamev([GLib.get_home_dir(), '.local', 'lib', 'meeting-recorder', 'recorder']);
}

export function outputRoot(settings) {
    const path = settings.get_string('output-directory');
    if (path && GLib.path_is_absolute(path))
        return Gio.File.new_for_path(path);

    const documents = GLib.get_user_special_dir(GLib.UserDirectory.DIRECTORY_DOCUMENTS);
    return Gio.File.new_for_path(documents ?? GLib.get_home_dir()).get_child('Recorder');
}

// Snapshot the settings at Start. Changes made while recording affect the
// next job only, including the output location and expected exports.
export function recordingOptions(settings) {
    const transcript = settings.get_boolean('export-transcript');
    const summary = settings.get_boolean('export-summary');
    const audioOnly = !transcript && !summary;
    const echoCancellation = !audioOnly && settings.get_boolean('echo-cancellation');
    const flags = [];
    if (!transcript)
        flags.push('--no-transcript');
    if (!summary)
        flags.push('--no-summary');
    if (echoCancellation)
        flags.push('--echo-cancellation');
    if (settings.get_boolean('keep-audio') || audioOnly || echoCancellation)
        flags.push('--keep-audio');
    if (settings.get_boolean('offline'))
        flags.push('--offline');
    if (settings.get_string('acceleration') === 'cpu')
        flags.push('--cpu-only');

    const sharedMic = settings.get_boolean('shared-mic');
    if (sharedMic)
        flags.push('--shared-mic');
    for (const key of ['mic', 'sink', 'mic-name', 'language', 'summary-language', 'asr-model', 'summary-model']) {
        if (key === 'mic-name' && sharedMic)
            continue;
        const value = settings.get_string(key).trim();
        if (value && !(key.endsWith('-model') && value === 'profile'))
            flags.push(`--${key}=${value}`);
    }

    return {profile: settings.get_string('profile'), flags, transcript, summary};
}
