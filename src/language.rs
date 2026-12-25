//! Languages supported by every speech and notes model, and their export labels.
use serde::{Deserialize, Serialize};

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    clap::ValueEnum,
    Serialize,
    Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    /// Arabic
    Ar,
    /// German
    De,
    /// Greek
    El,
    /// English
    En,
    /// Spanish
    Es,
    /// French
    Fr,
    /// Italian
    It,
    /// Japanese
    Ja,
    /// Korean
    Ko,
    /// Dutch
    Nl,
    /// Polish
    Pl,
    /// Portuguese
    Pt,
    /// Vietnamese
    Vi,
    /// Chinese
    Zh,
}

struct Info {
    code: &'static str,
    title: &'static str,
    labels: &'static Labels,
}

impl Language {
    fn info(self) -> Info {
        let (code, title, labels) = match self {
            Self::Auto => ("auto", "Automatic", &ENGLISH),
            Self::Ar => ("ar", "Arabic", &ARABIC),
            Self::De => ("de", "German", &GERMAN),
            Self::El => ("el", "Greek", &GREEK),
            Self::En => ("en", "English", &ENGLISH),
            Self::Es => ("es", "Spanish", &SPANISH),
            Self::Fr => ("fr", "French", &FRENCH),
            Self::It => ("it", "Italian", &ITALIAN),
            Self::Ja => ("ja", "Japanese", &JAPANESE),
            Self::Ko => ("ko", "Korean", &KOREAN),
            Self::Nl => ("nl", "Dutch", &DUTCH),
            Self::Pl => ("pl", "Polish", &POLISH),
            Self::Pt => ("pt", "Portuguese", &PORTUGUESE),
            Self::Vi => ("vi", "Vietnamese", &VIETNAMESE),
            Self::Zh => ("zh", "Chinese", &CHINESE),
        };
        Info {
            code,
            title,
            labels,
        }
    }

    /// English name for selection menus.
    pub fn title(self) -> &'static str {
        self.info().title
    }

    /// ISO 639-1 code, or `auto`.
    pub(crate) fn code(self) -> &'static str {
        self.info().code
    }

    /// Export labels. Without a known language they are English.
    pub(crate) fn labels(self) -> &'static Labels {
        self.info().labels
    }
}

pub(crate) struct Labels {
    pub transcript: &'static str,
    pub notes: &'static str,
    pub summary: &'static str,
    pub decisions: &'static str,
    pub actions: &'static str,
    pub questions: &'static str,
    pub changes: &'static str,
    pub no_speech: &'static str,
    pub none_recorded: &'static str,
    /// Precedes a time range.
    pub missing: &'static str,
    pub end: &'static str,
    pub overlap: &'static str,
    pub unknown: &'static str,
    pub unassigned: &'static str,
    pub no_deadline: &'static str,
    /// The person at a personal microphone.
    pub me: &'static str,
    /// Precedes a speaker number.
    pub speaker: &'static str,
}

const ARABIC: Labels = Labels {
    transcript: "التفريغ النصي",
    notes: "ملاحظات الاجتماع",
    summary: "الملخص",
    decisions: "القرارات والنتائج",
    actions: "المهام",
    questions: "أسئلة مفتوحة",
    changes: "تغييرات أثناء الاجتماع",
    no_speech: "لم يتم اكتشاف أي كلام.",
    none_recorded: "لا يوجد.",
    missing: "ملاحظات مفقودة للفترة",
    end: "النهاية",
    overlap: "متزامن",
    unknown: "غير معروف",
    unassigned: "غير مسندة",
    no_deadline: "بدون موعد نهائي",
    me: "أنا",
    speaker: "المتحدث",
};

const GERMAN: Labels = Labels {
    transcript: "Transkript",
    notes: "Besprechungsnotizen",
    summary: "Kurzfassung",
    decisions: "Entscheidungen und Ergebnisse",
    actions: "Aufgaben",
    questions: "Offene Fragen",
    changes: "Im Meeting geändert",
    no_speech: "Keine Sprache erkannt.",
    none_recorded: "Keine Angaben.",
    missing: "Notizen fehlen für",
    end: "Ende",
    overlap: "gleichzeitig",
    unknown: "Unbekannt",
    unassigned: "Nicht zugewiesen",
    no_deadline: "Keine Frist",
    me: "Ich",
    speaker: "Sprecher",
};

const GREEK: Labels = Labels {
    transcript: "Απομαγνητοφώνηση",
    notes: "Σημειώσεις συνάντησης",
    summary: "Σύνοψη",
    decisions: "Αποφάσεις και αποτελέσματα",
    actions: "Ενέργειες",
    questions: "Ανοιχτά ερωτήματα",
    changes: "Αλλαγές κατά τη συνάντηση",
    no_speech: "Δεν εντοπίστηκε ομιλία.",
    none_recorded: "Καμία καταγραφή.",
    missing: "Λείπουν σημειώσεις για",
    end: "τέλος",
    overlap: "ταυτόχρονα",
    unknown: "Άγνωστος",
    unassigned: "Χωρίς ανάθεση",
    no_deadline: "Χωρίς προθεσμία",
    me: "Εγώ",
    speaker: "Ομιλητής",
};

const ENGLISH: Labels = Labels {
    transcript: "Transcript",
    notes: "Meeting notes",
    summary: "Executive summary",
    decisions: "Decisions and outcomes",
    actions: "Action items",
    questions: "Open questions",
    changes: "Changed during the meeting",
    no_speech: "No speech detected.",
    none_recorded: "None recorded.",
    missing: "Notes missing for",
    end: "end",
    overlap: "overlap",
    unknown: "Unknown",
    unassigned: "Unassigned",
    no_deadline: "No deadline set",
    me: "Me",
    speaker: "Speaker",
};

const SPANISH: Labels = Labels {
    transcript: "Transcripción",
    notes: "Notas de la reunión",
    summary: "Resumen",
    decisions: "Decisiones y resultados",
    actions: "Tareas",
    questions: "Preguntas abiertas",
    changes: "Cambios durante la reunión",
    no_speech: "No se detectó voz.",
    none_recorded: "Nada registrado.",
    missing: "Faltan notas de",
    end: "fin",
    overlap: "simultáneo",
    unknown: "Desconocido",
    unassigned: "Sin asignar",
    no_deadline: "Sin fecha límite",
    me: "Yo",
    speaker: "Hablante",
};

const FRENCH: Labels = Labels {
    transcript: "Transcription",
    notes: "Notes de réunion",
    summary: "Résumé",
    decisions: "Décisions et résultats",
    actions: "Tâches",
    questions: "Questions ouvertes",
    changes: "Modifié pendant la réunion",
    no_speech: "Aucune parole détectée.",
    none_recorded: "Aucun élément.",
    missing: "Notes manquantes pour",
    end: "fin",
    overlap: "simultané",
    unknown: "Inconnu",
    unassigned: "Non attribué",
    no_deadline: "Sans échéance",
    me: "Moi",
    speaker: "Intervenant",
};

const ITALIAN: Labels = Labels {
    transcript: "Trascrizione",
    notes: "Note della riunione",
    summary: "Sintesi",
    decisions: "Decisioni e risultati",
    actions: "Attività",
    questions: "Domande aperte",
    changes: "Modifiche durante la riunione",
    no_speech: "Nessun parlato rilevato.",
    none_recorded: "Nessun elemento.",
    missing: "Note mancanti per",
    end: "fine",
    overlap: "simultaneo",
    unknown: "Sconosciuto",
    unassigned: "Non assegnato",
    no_deadline: "Nessuna scadenza",
    me: "Io",
    speaker: "Interlocutore",
};

const JAPANESE: Labels = Labels {
    transcript: "文字起こし",
    notes: "議事録",
    summary: "要約",
    decisions: "決定事項と結果",
    actions: "タスク",
    questions: "未解決の質問",
    changes: "会議中の変更",
    no_speech: "音声が検出されませんでした。",
    none_recorded: "記録なし。",
    missing: "メモの欠落:",
    end: "終了",
    overlap: "同時発話",
    unknown: "不明",
    unassigned: "未割り当て",
    no_deadline: "期限なし",
    me: "自分",
    speaker: "話者",
};

const KOREAN: Labels = Labels {
    transcript: "녹취록",
    notes: "회의록",
    summary: "요약",
    decisions: "결정 사항 및 결과",
    actions: "할 일",
    questions: "미해결 질문",
    changes: "회의 중 변경 사항",
    no_speech: "음성이 감지되지 않았습니다.",
    none_recorded: "기록 없음.",
    missing: "메모 누락:",
    end: "끝",
    overlap: "동시 발화",
    unknown: "알 수 없음",
    unassigned: "미지정",
    no_deadline: "기한 없음",
    me: "나",
    speaker: "화자",
};

const DUTCH: Labels = Labels {
    transcript: "Transcript",
    notes: "Vergadernotities",
    summary: "Samenvatting",
    decisions: "Besluiten en uitkomsten",
    actions: "Actiepunten",
    questions: "Open vragen",
    changes: "Gewijzigd tijdens de vergadering",
    no_speech: "Geen spraak gedetecteerd.",
    none_recorded: "Niets genoteerd.",
    missing: "Notities ontbreken voor",
    end: "einde",
    overlap: "gelijktijdig",
    unknown: "Onbekend",
    unassigned: "Niet toegewezen",
    no_deadline: "Geen deadline",
    me: "Ik",
    speaker: "Spreker",
};

const POLISH: Labels = Labels {
    transcript: "Transkrypcja",
    notes: "Notatki ze spotkania",
    summary: "Podsumowanie",
    decisions: "Decyzje i ustalenia",
    actions: "Zadania",
    questions: "Otwarte pytania",
    changes: "Zmiany w trakcie spotkania",
    no_speech: "Nie wykryto mowy.",
    none_recorded: "Brak wpisów.",
    missing: "Brak notatek dla",
    end: "koniec",
    overlap: "jednocześnie",
    unknown: "Nieznany",
    unassigned: "Nieprzypisane",
    no_deadline: "Bez terminu",
    me: "Ja",
    speaker: "Mówca",
};

const PORTUGUESE: Labels = Labels {
    transcript: "Transcrição",
    notes: "Notas da reunião",
    summary: "Resumo",
    decisions: "Decisões e resultados",
    actions: "Tarefas",
    questions: "Perguntas em aberto",
    changes: "Alterações durante a reunião",
    no_speech: "Nenhuma fala detectada.",
    none_recorded: "Nada registrado.",
    missing: "Faltam notas de",
    end: "fim",
    overlap: "simultâneo",
    unknown: "Desconhecido",
    unassigned: "Não atribuído",
    no_deadline: "Sem prazo",
    me: "Eu",
    speaker: "Falante",
};

const VIETNAMESE: Labels = Labels {
    transcript: "Bản chép lời",
    notes: "Ghi chú cuộc họp",
    summary: "Tóm tắt",
    decisions: "Quyết định và kết quả",
    actions: "Việc cần làm",
    questions: "Câu hỏi còn mở",
    changes: "Thay đổi trong cuộc họp",
    no_speech: "Không phát hiện giọng nói.",
    none_recorded: "Không có nội dung.",
    missing: "Thiếu ghi chú cho",
    end: "kết thúc",
    overlap: "nói cùng lúc",
    unknown: "Không rõ",
    unassigned: "Chưa phân công",
    no_deadline: "Không có thời hạn",
    me: "Tôi",
    speaker: "Người nói",
};

const CHINESE: Labels = Labels {
    transcript: "转写记录",
    notes: "会议纪要",
    summary: "摘要",
    decisions: "决定与结果",
    actions: "待办事项",
    questions: "未决问题",
    changes: "会议中的变更",
    no_speech: "未检测到语音。",
    none_recorded: "无记录。",
    missing: "纪要缺失:",
    end: "结束",
    overlap: "同时发言",
    unknown: "未知",
    unassigned: "未分配",
    no_deadline: "无截止日期",
    me: "我",
    speaker: "说话人",
};

#[cfg(test)]
mod tests {
    use super::*;
    use clap::ValueEnum;

    #[test]
    fn codes_match_the_cli_json_and_notes_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../notes.schema.json")).unwrap();
        let codes: Vec<_> = Language::value_variants()
            .iter()
            .map(|language| {
                let code = language.code();
                assert_eq!(serde_json::to_value(language).unwrap(), code);
                assert_eq!(language.to_possible_value().unwrap().get_name(), code);
                code
            })
            .filter(|&code| code != "auto")
            .collect();
        assert_eq!(
            schema["properties"]["language"]["enum"],
            serde_json::json!(codes)
        );
    }
}
