// Run with gjs -m tests/gnome/test.js. No session bus or desktop required.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {elapsed, loadCatalog, RecorderJob} from '../../gnome-extension/recorder.js';
import {recordingOptions, outputRoot, profileLabel} from '../../gnome-extension/settings.js';

const executable = Gio.File.new_for_uri(import.meta.url).get_parent().get_child('mock-recorder').get_path();
const root = Gio.File.new_for_path(GLib.dir_make_tmp('recorder-gjs-XXXXXX'));

function assert(value, reason) {
    if (!value)
        throw new Error(reason);
}

const defaults = {profile: 'high-accuracy', transcript: true, summary: true, flags: ['--offline']};

function exercise(name, options = defaults) {
    return new Promise((resolve, reject) => {
        const directory = root.get_child(name);
        const stages = [];
        const timeout = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 5, () => {
            reject(new Error(name + ' timed out'));
            job.detach();
            return GLib.SOURCE_REMOVE;
        });
        const finish = () => {
            GLib.Source.remove(timeout);
            resolve({job, stages});
        };

        const job = new RecorderJob(executable, directory, options, () => {
            if (job.phase === 'recording') {
                if (name === 'detach') {
                    job.detach();
                    GLib.timeout_add(GLib.PRIORITY_DEFAULT, 20, () => {
                        if (!directory.query_exists(null))
                            return GLib.SOURCE_CONTINUE;
                        directory.delete(null);
                        finish();
                        return GLib.SOURCE_REMOVE;
                    });
                    return;
                }
                job.stop();
                job.stop();
            } else if (job.phase === 'processing') {
                stages.push(job.stage.track ?? job.stage.event);
                if (name === 'cancel' && job.stage.event === 'summarizing')
                    job.cancelProcessing();
            } else if (['complete', 'cancelled', 'failed'].includes(job.phase)) {
                finish();
            }
        });
    });
}

try {
    assert(profileLabel({title: 'High Accuracy', bytes: 39595607008}) === 'High Accuracy · 39.60 GB',
        'high accuracy profile size');
    assert(elapsed(0, 3602 * GLib.USEC_PER_SEC) === '01:00:02', 'hour rollover');
    const catalog = async (json, status = 0) => {
        GLib.setenv('MOCK_CATALOG', json, true);
        GLib.setenv('MOCK_STATUS', String(status), true);
        try {
            return await loadCatalog(executable, new Gio.Cancellable());
        } catch (e) {
            return null;
        }
    };
    assert((await catalog('{"profiles":{},"languages":{"de":"German"}}')).languages.de === 'German', 'current catalog');
    assert(await catalog('{"profiles":{}}') === null, 'a CLI without languages needs an update');
    assert(await catalog('{}', 1) === null, 'failed catalog query');
    const {job, stages} = await exercise('Demo & review 16.30');
    assert(job.phase === 'complete' && job.hasTranscript && job.hasSummary, 'successful exports');
    assert(stages.join(' ').includes('mic system diarizing transcript summarizing'), 'ordered events');
    const values = {
        profile: 'high-accuracy', offline: true, acceleration: 'auto',
        'asr-model': 'cohere2-nano', 'summary-model': 'qwen3.5-4b',
        language: 'de', 'summary-language': 'en',
        mic: 'mic A', sink: 'output', 'mic-name': 'Lea & Jan',
        'output-directory': '/tmp/Meeting notes',
    };
    const settings = {get_boolean: key => Boolean(values[key]), get_string: key => values[key]};
    assert(outputRoot(settings).get_path() === '/tmp/Meeting notes', 'output directory');
    const savedName = values['mic-name'];
    values['shared-mic'] = true;
    const shared = recordingOptions(settings).flags;
    assert(shared.includes('--shared-mic') && !shared.some(flag => flag.startsWith('--mic-name')),
        'shared microphone omits the saved name');
    values['shared-mic'] = false;
    const personal = recordingOptions(settings).flags;
    assert(!personal.includes('--shared-mic') && personal.includes(`--mic-name=${savedName}`),
        'personal microphone restores the saved name');
    values['export-transcript'] = true;
    const unprocessed = recordingOptions(settings).flags;
    values['echo-cancellation'] = true;
    assert(!unprocessed.includes('--echo-cancellation') && !unprocessed.includes('--keep-audio'),
        'echo cancellation is opt-in and applies to the next recording');
    for (const [name, transcript, summary] of [
        ['audio-only', false, false], ['transcript-only', true, false], ['summary-only', false, true],
    ]) {
        values['export-transcript'] = transcript;
        values['export-summary'] = summary;
        const options = recordingOptions(settings);
        assert(options.flags.includes('--echo-cancellation') === (transcript || summary) &&
            options.flags.includes('--keep-audio'), 'echo cancellation and retention for ' + name);
        const result = await exercise(name, options);
        assert(result.job.phase === 'complete' && result.job.hasTranscript === transcript &&
            result.job.hasSummary === summary, name);
    }
    values['echo-cancellation'] = false;
    assert(!recordingOptions(settings).flags.includes('--keep-audio'), 'restore saved retention setting');
    values['asr-model'] = 'whisper-turbo';
    values['summary-model'] = 'gemma4-e4b';
    const overrides = recordingOptions(settings).flags;
    assert(overrides.includes('--asr-model=whisper-turbo') && overrides.includes('--summary-model=gemma4-e4b'),
        'independent model overrides');
    values['summary-model'] = 'qwen4-35b-a3b';
    assert(recordingOptions(settings).flags.includes('--summary-model=qwen4-35b-a3b'), 'Qwen4 override');
    values['asr-model'] = values['summary-model'] = 'profile';
    values['keep-audio'] = true;
    const {flags} = recordingOptions(settings);
    assert(flags.includes('--keep-audio') && !flags.some(flag => flag.includes('-model=')), 'profile defaults');
    values.acceleration = 'cpu';
    assert(!flags.includes('--cpu-only') && recordingOptions(settings).flags.includes('--cpu-only'),
        'CPU only applies to the next recording');
    const {job: failed} = await exercise('fail');
    assert(failed.phase === 'failed' && failed.error === 'summary failed', 'CLI error');
    assert(failed.hasTranscript && !failed.hasSummary, 'partial output');
    const {job: cancelled} = await exercise('cancel');
    assert(cancelled.phase === 'cancelled' && cancelled.hasTranscript, 'processing cancellation');
    for (const name of ['malformed', 'unexpected', 'mismatch'])
        assert((await exercise(name)).job.phase === 'failed', name);
    await exercise('detach');
    print('GNOME recorder tests passed');
} finally {
    root.delete(null);
}
