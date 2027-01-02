/** A review opened from a recording screen, for the workspace to show. */
export const REVIEW_OPENED = "pseudocraft-recording-review";
/** The names review asks for the transcript it was made from. */
export const EDIT_TRANSCRIPT = "pseudocraft:edit-transcript";
export type EditTranscript = {
  /** The review to come back to, with the standard answers given in it. */
  token: string;
  decisions: unknown[];
  /** Where to open: a word of the transcript, by its paragraph. */
  focus?: { paragraph: number; word: string };
};
/** Models were installed, or an installation started, from outside the workspace. */
export const MODELS_CHANGED = "pseudocraft:models-changed";
/** True while a recording screen is shown, for the workspace to stay quiet. */
export const RECORDING_SCREEN = "pseudocraft:recording-screen";
