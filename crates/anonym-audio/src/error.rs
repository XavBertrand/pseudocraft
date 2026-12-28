use std::fmt;

/// Why a recording is refused. Messages carry neither file name nor content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLarge,
    TooLong,
    UnsupportedFormat,
    NotARecording,
    Video,
    Encrypted,
    Damaged,
    Truncated,
    NoAudio,
    Unreadable,
    Cancelled,
}

impl Refusal {
    pub const ALL: [Self; 12] = [
        Self::Empty,
        Self::TooLarge,
        Self::TooLong,
        Self::UnsupportedFormat,
        Self::NotARecording,
        Self::Video,
        Self::Encrypted,
        Self::Damaged,
        Self::Truncated,
        Self::NoAudio,
        Self::Unreadable,
        Self::Cancelled,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Empty => "audio_empty",
            Self::TooLarge => "audio_too_large",
            Self::TooLong => "audio_too_long",
            Self::UnsupportedFormat => "audio_unsupported_format",
            Self::NotARecording => "audio_not_a_recording",
            Self::Video => "audio_video",
            Self::Encrypted => "audio_encrypted",
            Self::Damaged => "audio_damaged",
            Self::Truncated => "audio_truncated",
            Self::NoAudio => "audio_no_sound",
            Self::Unreadable => "audio_unreadable",
            Self::Cancelled => "audio_cancelled",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Ce fichier est vide.",
            Self::TooLarge => "Cet enregistrement est trop volumineux (2 Gio au maximum).",
            Self::TooLong => "Cet enregistrement dépasse 3 heures.",
            Self::UnsupportedFormat => {
                "Ce format d'enregistrement n'est pas encore pris en charge."
            }
            Self::NotARecording => "Ce fichier n'est pas un enregistrement audio reconnu.",
            Self::Video => {
                "Ce fichier contient une vidéo. Seuls les enregistrements audio sont pris en charge."
            }
            Self::Encrypted => "Cet enregistrement est protégé ou chiffré.",
            Self::Damaged => "Cet enregistrement est abîmé et ne peut pas être lu en entier.",
            Self::Truncated => {
                "Cet enregistrement est incomplet : la fin manque. Aucune transcription n'est produite."
            }
            Self::NoAudio => "Ce fichier ne contient aucun son.",
            Self::Unreadable => "Ce fichier ne peut pas être lu.",
            Self::Cancelled => "Traitement annulé.",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for Refusal {}
