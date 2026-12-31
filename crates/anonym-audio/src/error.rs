use std::fmt;

/// Why a recording is refused. Messages carry neither file name nor content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLarge,
    TooLong,
    UnsupportedFormat,
    /// Recognised, and not read: the message says which.
    UnsupportedAac,
    UnsupportedAmr,
    UnsupportedOpus,
    UnsupportedOgg,
    UnsupportedFlac,
    UnsupportedAlac,
    UnsupportedMatroska,
    UnsupportedWma,
    UnsupportedAiff,
    UnsupportedCaf,
    UnsupportedWav,
    NotARecording,
    Video,
    Encrypted,
    Damaged,
    Truncated,
    NoAudio,
    Unreadable,
    /// Not the file which was chosen any more.
    Changed,
    Cancelled,
}

impl Refusal {
    pub const ALL: [Self; 24] = [
        Self::Empty,
        Self::TooLarge,
        Self::TooLong,
        Self::UnsupportedFormat,
        Self::UnsupportedAac,
        Self::UnsupportedAmr,
        Self::UnsupportedOpus,
        Self::UnsupportedOgg,
        Self::UnsupportedFlac,
        Self::UnsupportedAlac,
        Self::UnsupportedMatroska,
        Self::UnsupportedWma,
        Self::UnsupportedAiff,
        Self::UnsupportedCaf,
        Self::UnsupportedWav,
        Self::NotARecording,
        Self::Video,
        Self::Encrypted,
        Self::Damaged,
        Self::Truncated,
        Self::NoAudio,
        Self::Unreadable,
        Self::Changed,
        Self::Cancelled,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Empty => "audio_empty",
            Self::TooLarge => "audio_too_large",
            Self::TooLong => "audio_too_long",
            Self::UnsupportedFormat => "audio_unsupported_format",
            Self::UnsupportedAac => "audio_unsupported_aac",
            Self::UnsupportedAmr => "audio_unsupported_amr",
            Self::UnsupportedOpus => "audio_unsupported_opus",
            Self::UnsupportedOgg => "audio_unsupported_ogg",
            Self::UnsupportedFlac => "audio_unsupported_flac",
            Self::UnsupportedAlac => "audio_unsupported_alac",
            Self::UnsupportedMatroska => "audio_unsupported_matroska",
            Self::UnsupportedWma => "audio_unsupported_wma",
            Self::UnsupportedAiff => "audio_unsupported_aiff",
            Self::UnsupportedCaf => "audio_unsupported_caf",
            Self::UnsupportedWav => "audio_unsupported_wav",
            Self::NotARecording => "audio_not_a_recording",
            Self::Video => "audio_video",
            Self::Encrypted => "audio_encrypted",
            Self::Damaged => "audio_damaged",
            Self::Truncated => "audio_truncated",
            Self::NoAudio => "audio_no_sound",
            Self::Unreadable => "audio_unreadable",
            Self::Changed => "audio_changed",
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
            Self::UnsupportedAac => {
                "Format non pris en charge : AAC, variante non prise en charge."
            }
            Self::UnsupportedAmr => "Format non pris en charge : AMR.",
            Self::UnsupportedOpus => "Format non pris en charge : Opus.",
            Self::UnsupportedOgg => "Format non pris en charge : Ogg.",
            Self::UnsupportedFlac => "Format non pris en charge : FLAC.",
            Self::UnsupportedAlac => "Format non pris en charge : Apple Lossless.",
            Self::UnsupportedMatroska => "Format non pris en charge : Matroska ou WebM.",
            Self::UnsupportedWma => "Format non pris en charge : WMA.",
            Self::UnsupportedAiff => "Format non pris en charge : AIFF.",
            Self::UnsupportedCaf => "Format non pris en charge : CAF.",
            Self::UnsupportedWav => "Format non pris en charge : WAV compressé.",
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
            Self::Changed => {
                "Cet enregistrement a été déplacé ou modifié. Choisissez-le de nouveau."
            }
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
