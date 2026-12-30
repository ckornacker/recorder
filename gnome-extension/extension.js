import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {elapsed, query, RecorderJob} from './recorder.js';
import {executable, outputRoot, profileLabel, recordingOptions} from './settings.js';

function progress(stage) {
    switch (stage?.event) {
    case 'cancelling_echo':
        return 'Cancelling microphone echo…';
    case 'preparing':
    case 'verifying':
        return 'Checking models…';
    case 'download':
        return `Downloading models · ${Math.floor(100 * stage.bytes / stage.total)}%`;
    case 'transcribing':
        return 'Transcribing microphone and system audio…';
    case 'diarizing':
        return 'Identifying speakers…';
    case 'transcript':
        return 'Transcript saved';
    case 'summarizing':
        return stage.total > 1 ? `Writing summary · ${stage.part} of ${stage.total}` : 'Writing summary…';
    default:
        return 'Preparing audio…';
    }
}

class MeetingRecorderIndicator extends PanelMenu.Button {
    static {
        GObject.registerClass(this);
    }

    constructor(extension) {
        super(0.5, extension.metadata.name);
        this._name = extension.metadata.name;
        this._settings = extension.getSettings();
        this._cancel = new Gio.Cancellable();
        const box = new St.BoxLayout({style_class: 'panel-status-menu-box'});
        this._icon = new St.Icon({style_class: 'system-status-icon'});
        this._label = new St.Label({y_align: Clutter.ActorAlign.CENTER});
        box.add_child(this._icon);
        box.add_child(this._label);
        this.add_child(box);

        const {menu} = this;
        const header = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        const lines = new St.BoxLayout({
            orientation: Clutter.Orientation.VERTICAL,
            style_class: 'recorder-header',
        });
        this._title = new St.Label({style_class: 'recorder-title'});
        this._detail = new St.Label({style_class: 'recorder-detail'});
        lines.add_child(this._title);
        lines.add_child(this._detail);
        header.add_child(lines);
        menu.addMenuItem(header);

        this._action = menu.addAction('Start Recording', () => this._activate(), 'media-record-symbolic');
        this._profile = new PopupMenu.PopupSubMenuMenuItem('Profile', true);
        this._profile.icon.icon_name = 'preferences-system-details-symbolic';
        menu.addMenuItem(this._profile);
        this._settings.connectObject('changed', () => this._render(), this);
        this._addProfiles();
        this._results = new PopupMenu.PopupSeparatorMenuItem();
        menu.addMenuItem(this._results);
        this._transcript = menu.addAction('Open Transcript', () => this._open('transcript.md'), 'document-open-symbolic');
        this._summary = menu.addAction('Open Summary', () => this._open('summary.md'), 'view-list-bullet-symbolic');
        this._folder = menu.addAction('Open Recordings Folder', () => this._open(), 'folder-open-symbolic');
        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this._preferences = menu.addAction('Preferences…', () => extension.openPreferences(), 'preferences-system-symbolic');
        menu.connect('open-state-changed', (_menu, open) => {
            if (open && !this._job)
                this._restore();
        });

        this.connect('destroy', () => {
            this._job?.detach();
            this._cancel.cancel();
            this._stopTimer();
        });
        this._directory = null;
        this._showResults(false, false);
        this._restore();
        this._render();
    }

    async _addProfiles() {
        let catalog;
        try {
            catalog = await query(executable(), '--capabilities', this._cancel);
        } catch (e) {
            // Preferences can still explain how to install the local backend.
            return;
        }
        if (this._cancel.is_cancelled())
            return;

        this._profiles = catalog.profiles;
        const choices = new Map();
        for (const [id, profile] of Object.entries(this._profiles)) {
            const item = this._profile.menu.addAction(profileLabel(profile), () => {
                this._settings.set_string('profile', id);
            });
            choices.set(id, item);
        }
        this._profile.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        const offline = new PopupMenu.PopupSwitchMenuItem('Offline Only', this._settings.get_boolean('offline'));
        offline.connect('toggled', (_item, state) => this._settings.set_boolean('offline', state));
        this._profile.menu.addMenuItem(offline);
        const update = () => {
            const current = this._settings.get_string('profile');
            const custom = this._settings.get_string('asr-model') !== 'profile' ||
                this._settings.get_boolean('export-summary') && this._settings.get_string('summary-model') !== 'profile';
            this._profile.label.text = `Profile · ${this._profiles[current].title}${custom ? ' (custom)' : ''}`;
            offline.setToggleState(this._settings.get_boolean('offline'));
            for (const [id, item] of choices)
                item.setOrnament(id === current ? PopupMenu.Ornament.DOT : PopupMenu.Ornament.NONE);
        };
        this._settings.connectObject('changed', update, this);
        update();
        this._render();
    }

    _activate() {
        if (this._job) {
            if (this._job.phase === 'processing')
                this._job.cancelProcessing();
            else
                this._job.stop();
            return;
        }

        const name = GLib.DateTime.new_now_local().format('%Y-%m-%d %H.%M.%S.recording');
        const directory = outputRoot(this._settings).get_child(name);
        this._message = null;
        try {
            this._job = new RecorderJob(executable(), directory, recordingOptions(this._settings), () => this._onProgress());
        } catch (e) {
            this._message = 'Could not start Recorder';
            Main.notify(this._message, 'Run the Meeting Recorder installer to install the local CLI.');
        }
        this._render();
    }

    _onProgress() {
        const job = this._job;
        if ((job.startedAt || ['processing', 'saving'].includes(job.phase)) && this._directory !== job.directory) {
            this._directory = job.directory;
            this._settings.set_string('last-meeting', job.directory.get_path());
        }
        if (this._directory === job.directory)
            this._showResults(job.hasTranscript, job.hasSummary);

        if (job.phase === 'complete') {
            if (job.hasTranscript && job.hasSummary)
                this._message = 'Transcript and summary ready';
            else if (job.hasTranscript)
                this._message = 'Transcript ready';
            else if (job.hasSummary)
                this._message = 'Summary ready';
            else
                this._message = 'Audio recording saved';
            Main.notify(this._message, job.warning ?? 'Open the recording from Meeting Recorder in the top bar.');
        } else if (job.phase === 'cancelled') {
            this._message = 'Processing cancelled';
            Main.notify(this._message, 'Recorded audio was kept in the meeting folder.');
        } else if (job.phase === 'failed') {
            this._message = job.hasTranscript && job.options.summary ? 'Summary failed · transcript saved' : 'Recorder failed';
            const reason = job.error.replace(/\s+/g, ' ').slice(-220);
            Main.notify(this._message, reason);
        }

        if (this._message)
            this._job = null;
        this._render();
    }

    _render() {
        const phase = this._job?.phase;
        const live = phase === 'recording';
        const audioOnly = !this._settings.get_boolean('export-transcript') && !this._settings.get_boolean('export-summary');
        let panel = '';
        let icon = 'audio-input-microphone-symbolic';
        let title = this._name;
        let detail = 'Microphone and all system audio';
        let action = audioOnly ? 'Start Audio-Only Recording' : 'Start Recording';
        let actionIcon = 'media-record-symbolic';

        if (['starting', 'recording', 'stopping'].includes(phase)) {
            icon = 'media-record-symbolic';
            title = live ? 'Recording' : phase === 'starting' ? 'Starting…' : 'Stopping…';
            panel = live ? elapsed(this._job.startedAt) : title;
            action = phase === 'stopping' ? 'Stopping…' : 'Stop Recording';
            actionIcon = 'media-playback-stop-symbolic';
        } else if (phase === 'saving') {
            title = panel = action = 'Saving audio…';
            icon = 'document-save-symbolic';
        } else if (phase) {
            icon = 'content-loading-symbolic';
            title = phase === 'cancelling' ? 'Cancelling…' : 'Processing';
            panel = title;
            detail = progress(this._job.stage);
            action = 'Cancel Processing';
            actionIcon = 'process-stop-symbolic';
        } else if (this._message) {
            title = this._message;
        }

        this._icon.icon_name = icon;
        this._icon.style_class = live ? 'system-status-icon recorder-live' : 'system-status-icon';
        this._label.text = panel;
        this._label.visible = panel !== '';
        this.accessible_name = phase ? `${this._name}, ${title}, ${detail}` : this._name;
        this._title.text = title;
        this._detail.text = detail;
        this._action.label.text = action;
        this._action.setIcon(actionIcon);
        this._action.setSensitive(!['stopping', 'cancelling', 'saving'].includes(phase));
        this._profile.visible = Boolean(this._profiles) && !phase && !audioOnly;

        if (live && !this._timer) {
            this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 1000, () => {
                this._label.text = elapsed(this._job.startedAt);
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!live) {
            this._stopTimer();
        }
    }

    _stopTimer() {
        if (this._timer) {
            GLib.Source.remove(this._timer);
            this._timer = 0;
        }
    }

    _showResults(transcript, summary) {
        this._transcript.visible = transcript;
        this._summary.visible = summary;
        this._folder.visible = this._directory !== null;
        this._results.visible = this._folder.visible;
        if (this._directory) {
            const name = this._directory.get_basename();
            this._results.label.text = transcript || summary
                ? name.slice(0, 16).replace('.', ':') : 'Recordings';
        }
    }

    // Refresh on reopening the menu too. A job may finish while Shell has
    // disabled the extension, for example when the screen is locked.
    _restore() {
        const saved = this._settings.get_string('last-meeting');
        const name = GLib.path_get_basename(saved);
        if (!/^\d{4}-\d{2}-\d{2} \d{2}\.\d{2}\.\d{2}\.recording$/.test(name)) {
            this._directory = null;
            this._showResults(false, false);
            return;
        }
        const directory = Gio.File.new_for_path(saved);
        this._directory = directory;
        const cancel = this._cancel;
        const exists = filename => new Promise(resolve => {
            directory.get_child(filename).query_info_async('standard::type',
                Gio.FileQueryInfoFlags.NOFOLLOW_SYMLINKS, GLib.PRIORITY_DEFAULT, cancel, (file, result) => {
                    try {
                        resolve(file.query_info_finish(result).get_file_type() === Gio.FileType.REGULAR);
                    } catch (e) {
                        resolve(false);
                    }
                });
        });
        Promise.all([exists('transcript.md'), exists('summary.md')]).then(([transcript, summary]) => {
            if (!cancel.is_cancelled() && !this._job && directory === this._directory)
                this._showResults(transcript, summary);
        });
    }

    _open(filename = null) {
        const file = filename ? this._directory.get_child(filename) : this._directory.get_parent();
        const cancel = this._cancel;
        const context = global.create_app_launch_context(0, -1);
        Gio.AppInfo.launch_default_for_uri_async(file.get_uri(), context, cancel, (_source, result) => {
            try {
                Gio.AppInfo.launch_default_for_uri_finish(result);
            } catch (e) {
                if (!cancel.is_cancelled())
                    Main.notify('Could not open recording', e.message);
            }
        });
    }
}

export default class MeetingRecorder extends Extension {
    enable() {
        this._indicator = new MeetingRecorderIndicator(this);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
    }

    disable() {
        this._indicator?.destroy();
        this._indicator = null;
    }
}
