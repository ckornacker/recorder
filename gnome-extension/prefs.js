import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {loadCatalog, query} from './recorder.js';
import {executable, outputRoot, profileLabel} from './settings.js';

function button(icon, tooltip, action) {
    const widget = new Gtk.Button({
        icon_name: icon,
        tooltip_text: tooltip,
        valign: Gtk.Align.CENTER,
        css_classes: ['flat'],
    });
    widget.connect('clicked', action);
    return widget;
}

export default class RecorderPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        this._settings = this.getSettings();
        this._cancel = new Gio.Cancellable();
        this._signals = [];
        this._catalog = loadCatalog(executable(), this._cancel);
        this._catalog.catch(() => {
            if (!this._cancel.is_cancelled())
                window.add_toast(new Adw.Toast({title: 'Run the Meeting Recorder installer to update the local CLI'}));
        });
        window.set_default_size(620, 640);
        this._recording(window);
        this._models(window);
        this._exports(window);
        window.connect('close-request', () => {
            this._cancel.cancel();
            for (const id of this._signals)
                this._settings.disconnect(id);
            return false;
        });
    }

    _watch(key, update) {
        this._signals.push(this._settings.connect('changed::' + key, update));
        update();
    }

    _switch(group, key, title, subtitle) {
        const row = new Adw.SwitchRow({title, subtitle});
        this._settings.bind(key, row, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(row);
    }

    // Store stable values, never list indices. Replacing the list during a
    // device refresh must not write a transient default back to GSettings.
    _choice(group, key, title, choices) {
        const row = new Adw.ComboRow({title, use_subtitle: true, use_markup: false});
        group.add(row);
        let entries = [];
        let syncing = false;
        const sync = () => {
            syncing = true;
            const value = this._settings.get_string(key);
            entries = choices();
            if (!entries.some(([id]) => id === value))
                entries.push([value, 'Unavailable · ' + value]);
            row.model = Gtk.StringList.new(entries.map(([, label]) => label));
            row.selected = entries.findIndex(([id]) => id === value);
            syncing = false;
        };
        this._watch(key, () => {
            if (entries[row.selected]?.[0] !== this._settings.get_string(key))
                sync();
        });
        row.connect('notify::selected', () => {
            const value = entries[row.selected]?.[0];
            if (!syncing && value !== undefined && value !== this._settings.get_string(key))
                this._settings.set_string(key, value);
        });
        return {row, sync};
    }

    // The CLI defines the languages. Until it answers, only 'auto' is known.
    _language(group, key, title, automatic) {
        let languages = [];
        const choice = this._choice(group, key, title, () => [['auto', automatic], ...languages]);
        this._catalog.then(catalog => {
            if (this._cancel.is_cancelled())
                return;
            languages = Object.entries(catalog.languages).sort(([, a], [, b]) => a.localeCompare(b));
            choice.sync();
        }).catch(() => {}); // Reported once for the whole window.
        return choice;
    }

    _recording(window) {
        const page = new Adw.PreferencesPage({title: 'Recording', icon_name: 'audio-input-microphone-symbolic'});
        window.add(page);
        const sources = new Adw.PreferencesGroup({
            title: 'Audio Sources',
            description: 'The microphone and all sound on the selected output are recorded separately.',
        });
        page.add(sources);
        let devices = [];
        const choices = kind => {
            const nodes = devices.filter(d => d.kind === kind);
            const items = nodes.map(d => {
                const duplicate = nodes.some(other => other !== d && other.name === d.name);
                const label = nodes.some(other => other !== d && other.description === d.description)
                    ? d.description + ' · ' + d.serial : d.description;
                return [duplicate ? String(d.serial) : d.name, label];
            });
            return [['', 'System default'], ...items];
        };
        const mic = this._choice(sources, 'mic', 'Microphone', () => choices('mic'));
        const sink = this._choice(sources, 'sink', 'System audio output', () => choices('sink'));
        const refresh = button('view-refresh-symbolic', 'Refresh audio devices', () => load());
        sources.header_suffix = refresh;
        const load = async () => {
            refresh.sensitive = false;
            try {
                const data = await query(executable(), '--list-devices', this._cancel);
                if (!Array.isArray(data.devices))
                    throw new Error('Device discovery failed');
                devices = data.devices;
                if (this._cancel.is_cancelled())
                    return;
                mic.sync();
                sink.sync();
                if (devices.length === 0)
                    window.add_toast(new Adw.Toast({title: 'No PipeWire devices found'}));
            } catch (e) {
                if (!this._cancel.is_cancelled())
                    window.add_toast(new Adw.Toast({title: 'Check the Recorder installation and PipeWire session'}));
            } finally {
                if (!this._cancel.is_cancelled())
                    refresh.sensitive = true;
            }
        };
        load();

        const speech = new Adw.PreferencesGroup({
            title: 'Speech',
            description: 'For meetings in several languages, use Cohere with automatic detection. Whisper detects one language per track. Leave your name blank to use a default label.',
        });
        page.add(speech);
        this._language(speech, 'language', 'Spoken language', 'Detect automatically');
        this._switch(speech, 'echo-cancellation', 'Echo cancellation',
            'Reduce speaker playback picked up by the microphone before transcription. Quiet replies can be lost. Both original recordings are kept.');
        this._switch(speech, 'shared-mic', 'Shared microphone', 'Tell apart several people speaking into the microphone.');
        const name = new Adw.EntryRow({title: 'Your name in the transcript'});
        this._settings.bind('mic-name', name, 'text', Gio.SettingsBindFlags.DEFAULT);
        this._watch('shared-mic', () => {
            name.sensitive = !this._settings.get_boolean('shared-mic');
        });
        speech.add(name);
    }

    async _models(window) {
        const page = new Adw.PreferencesPage({title: 'Models', icon_name: 'applications-engineering-symbolic'});
        window.add(page);
        const defaults = new Adw.PreferencesGroup({
            title: 'Model Profile',
            description: 'Models run locally. Sizes are estimates for each profile with both exports enabled and no overrides.',
        });
        page.add(defaults);
        let catalog;
        try {
            catalog = await this._catalog;
        } catch (e) {
            if (!this._cancel.is_cancelled())
                defaults.description = 'Could not load models. Run the Meeting Recorder installer to update the local CLI.';
            return;
        }
        if (this._cancel.is_cancelled())
            return;

        const {profiles, asr_models: asrModels, summary_models: summaryModels} = catalog;
        this._choice(defaults, 'profile', 'Profile', () =>
            Object.entries(profiles).map(([id, p]) => [id, profileLabel(p)]));
        this._choice(defaults, 'acceleration', 'Acceleration', () => [
            ['auto', 'Automatic · Vulkan when available'], ['cpu', 'CPU only'],
        ]);
        this._switch(defaults, 'offline', 'Offline only', 'Use cached models and runtimes. Otherwise missing files download on first use.');

        const models = new Adw.PreferencesGroup({
            title: 'Individual Models',
            description: 'An explicit choice stays in effect when you switch profiles. Select the profile default to follow the preset.',
        });
        page.add(models);
        const profile = () => profiles[this._settings.get_string('profile')];
        const asr = this._choice(models, 'asr-model', 'Transcription', () => [
            ['profile', 'Profile default · ' + asrModels[profile().asr]], ...Object.entries(asrModels),
        ]);
        const summary = this._choice(models, 'summary-model', 'Summary', () => [
            ['profile', 'Profile default · ' + summaryModels[profile().summary]], ...Object.entries(summaryModels),
        ]);
        this._watch('profile', () => {
            asr.sync();
            summary.sync();
        });
        const update = () => {
            summary.row.sensitive = this._settings.get_boolean('export-summary');
            asr.row.sensitive = summary.row.sensitive || this._settings.get_boolean('export-transcript');
            defaults.sensitive = asr.row.sensitive;
        };
        this._watch('export-transcript', update);
        this._watch('export-summary', update);
    }

    _exports(window) {
        const page = new Adw.PreferencesPage({title: 'Exports', icon_name: 'document-save-symbolic'});
        window.add(page);
        const markdown = new Adw.PreferencesGroup({title: 'Markdown'});
        page.add(markdown);
        this._switch(markdown, 'export-transcript', 'Transcript', 'Save the full conversation with timestamps and speakers.');
        this._switch(markdown, 'export-summary', 'Summary', 'Save meeting notes, decisions and action items.');
        const language = this._language(markdown, 'summary-language', 'Summary language', 'Follow the meeting');

        const storage = new Adw.PreferencesGroup({title: 'Storage'});
        page.add(storage);
        this._directory(window, storage);
        const keep = new Adw.SwitchRow({title: 'Keep audio recordings'});
        storage.add(keep);
        const update = () => {
            language.row.sensitive = this._settings.get_boolean('export-summary');
            const audioOnly = !this._settings.get_boolean('export-transcript') && !this._settings.get_boolean('export-summary');
            const echoCancellation = this._settings.get_boolean('echo-cancellation');
            keep.sensitive = !audioOnly && !echoCancellation;
            keep.active = !keep.sensitive || this._settings.get_boolean('keep-audio');
            keep.subtitle = audioOnly ? 'Audio only. Both WAV files are kept and no models run.'
                : echoCancellation ? 'Echo cancellation keeps both original WAV files so you can retry without it.'
                : 'Keep both WAV files after successful export. They are always kept if processing fails.';
        };
        for (const key of ['export-transcript', 'export-summary', 'keep-audio', 'echo-cancellation'])
            this._watch(key, update);
        keep.connect('notify::active', () => {
            if (keep.sensitive)
                this._settings.set_boolean('keep-audio', keep.active);
        });
    }

    _directory(window, group) {
        const row = new Adw.ActionRow({title: 'Recordings folder', use_markup: false});
        group.add(row);
        const reset = button('edit-undo-symbolic', 'Restore default folder',
            () => this._settings.reset('output-directory'));
        const choose = button('folder-open-symbolic', 'Choose local folder', () => {
            const dialog = new Gtk.FileDialog({title: 'Choose Recordings Folder'});
            const current = outputRoot(this._settings);
            dialog.initial_folder = this._settings.get_string('output-directory') ? current : current.get_parent();
            dialog.select_folder(window, this._cancel, (source, result) => {
                try {
                    const path = source.select_folder_finish(result).get_path();
                    if (path)
                        this._settings.set_string('output-directory', path);
                    else
                        window.add_toast(new Adw.Toast({title: 'Choose a local folder'}));
                } catch (e) {
                    if (!this._cancel.is_cancelled() && !e.matches(Gtk.DialogError, Gtk.DialogError.DISMISSED))
                        window.add_toast(new Adw.Toast({title: 'Could not select the folder'}));
                }
            });
        });
        row.add_suffix(reset);
        row.add_suffix(choose);
        row.activatable_widget = choose;
        this._watch('output-directory', () => {
            row.subtitle = outputRoot(this._settings).get_path();
            reset.visible = Boolean(this._settings.get_string('output-directory'));
        });
    }
}
