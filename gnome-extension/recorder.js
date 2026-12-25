import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const SIGINT = 2;

// Read a single metadata event without starting a recording.
export async function query(executable, option, cancel) {
    const flags = Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE;
    const process = Gio.Subprocess.new([executable, option, '--json'], flags);
    const id = cancel.connect(() => process.force_exit());
    try {
        const stdout = await new Promise((resolve, reject) => {
            process.communicate_utf8_async(null, cancel, (proc, result) => {
                try {
                    const [, text] = proc.communicate_utf8_finish(result);
                    resolve(text);
                } catch (e) {
                    reject(e);
                }
            });
        });
        if (!process.get_successful())
            throw new Error('Recorder query failed');
        return JSON.parse(stdout);
    } finally {
        cancel.disconnect(id);
    }
}

// Models and languages for the preferences. An older CLI lists no languages.
export async function loadCatalog(executable, cancel) {
    const catalog = await query(executable, '--capabilities', cancel);
    if (!catalog.languages)
        throw new Error('The local Recorder CLI is outdated');
    return catalog;
}

export function elapsed(start, now = GLib.get_monotonic_time()) {
    const seconds = Math.floor((now - start) / GLib.USEC_PER_SEC);
    const parts = [Math.floor(seconds / 60) % 60, seconds % 60];
    if (seconds >= 3600)
        parts.unshift(Math.floor(seconds / 3600));
    return parts.map(n => String(n).padStart(2, '0')).join(':');
}

// One CLI invocation per meeting. Keep this independent of Shell actors so
// the real pipe, signal and JSONL behavior can also be exercised under gjs.
export class RecorderJob {
    constructor(executable, directory, options, changed) {
        this.directory = directory;
        this.options = options;
        this.phase = 'starting';
        this.stage = null;
        this.warning = null;
        this.error = null;
        this.hasTranscript = false;
        this.hasSummary = false;
        this._changed = changed;
        this._cancel = new Gio.Cancellable();

        const argv = [executable, '--record', '--json', '--stop-on-eof',
            '--profile', options.profile, '--output-dir', directory.get_path(), ...options.flags];

        const flags = Gio.SubprocessFlags.STDIN_PIPE | Gio.SubprocessFlags.STDOUT_PIPE |
            Gio.SubprocessFlags.STDERR_SILENCE;
        this._process = Gio.Subprocess.new(argv, flags);
        this._input = this._process.get_stdin_pipe();
        this._output = new Gio.DataInputStream({
            base_stream: this._process.get_stdout_pipe(),
        });
        this._read();
    }

    stop() {
        if (!['starting', 'recording'].includes(this.phase))
            return;

        this.phase = 'stopping';
        this._closeInput();
        this._changed?.();
    }

    cancelProcessing() {
        if (this.phase !== 'processing')
            return;

        this.phase = 'cancelling';
        this._process.send_signal(SIGINT);
        this._changed?.();
    }

    // On lock or disable, close the capture control pipe exactly once.
    // The CLI can finish its exports without the Shell or a stdout reader.
    detach() {
        this._changed = null;
        this._closeInput();
        this._cancel.cancel();
    }

    _closeInput() {
        if (!this._input)
            return;

        this._input.close_async(GLib.PRIORITY_DEFAULT, null, (stream, result) => {
            try {
                stream.close_finish(result);
            } catch (e) {
                if (this._process && ['starting', 'recording', 'stopping'].includes(this.phase))
                    this._process.send_signal(SIGINT);
            }
        });
        this._input = null;
    }

    _read() {
        this._output.read_line_async(GLib.PRIORITY_DEFAULT, this._cancel, (stream, result) => {
            let line;
            try {
                [line] = stream.read_line_finish_utf8(result);
                if (line !== null)
                    this._event(JSON.parse(line));
            } catch (e) {
                if (!this._cancel.is_cancelled())
                    this.error = 'Could not read the recorder’s progress.';
                line = null;
            }

            if (line === null || this._cancel.is_cancelled()) {
                this._closeInput();
                stream.close_async(GLib.PRIORITY_DEFAULT, null, null);
                if (!this._cancel.is_cancelled())
                    this._wait();
                return;
            }

            this._read();
            this._changed?.();
        });
    }

    _event(event) {
        switch (event.event) {
        case 'recording':
            if (this.phase === 'starting') {
                this.phase = 'recording';
                this.startedAt = GLib.get_monotonic_time();
            }
            break;
        case 'recorded':
            this._recorded = true;
            this.phase = this.options.transcript || this.options.summary ? 'processing' : 'saving';
            this.stage = event;
            break;
        case 'warning':
            this.warning = event.message;
            break;
        case 'transcript':
            this.hasTranscript = this._matches('transcript.md', event.path);
            this.stage = event;
            break;
        case 'complete':
            this.hasTranscript ||= this._matches('transcript.md', event.transcript);
            this.hasSummary = this._matches('summary.md', event.summary);
            this._complete = this._recorded &&
                (this.options.transcript ? this._matches('transcript.md', event.transcript) : event.transcript === null) &&
                (this.options.summary ? this.hasSummary : event.summary === null);
            break;
        case 'error':
            this.error = event.message;
            break;
        case 'cancelled':
            this._cancelled = true;
            break;
        default:
            this.stage = event;
        }
    }

    _matches(filename, path) {
        return this.directory.get_child(filename).get_path() === path;
    }

    // Drain stdout before checking exit status. A fast exit can otherwise
    // race the transcript or complete event already queued in the pipe.
    _wait() {
        this._process.wait_async(this._cancel, (process, result) => {
            try {
                process.wait_finish(result);
                if (this._cancelled)
                    this.phase = 'cancelled';
                else if (process.get_successful() && this._complete && !this.error)
                    this.phase = 'complete';
                else
                    this.phase = 'failed';
            } catch (e) {
                this.phase = 'failed';
            }
            if (this.phase === 'failed')
                this.error ||= 'Recorder exited before finishing. Check the CLI installation.';

            this._process = null;
            this._changed?.();
            this._changed = null;
        });
    }
}
