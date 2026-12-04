//! Pure rules for keeping an editor buffer and the file on disk in step (unit-tested).

/**
 * May a save overwrite the file? Yes if the disk still holds what we loaded, the file is gone
 * (`disk === null`, the save recreates it), or the user already saw the conflict and saved
 * again on purpose. Otherwise something else (an agent in the next pane) changed the file
 * since we loaded it, and a save would silently destroy that change.
 */
export const canOverwrite = (disk: string | null, loaded: string, confirmed: boolean): boolean =>
  disk === null || disk === loaded || confirmed;

/**
 * Should the editor use CRLF as its line separator? CodeMirror splits on any line break but
 * joins with "\n", so a CRLF file would save as LF. Only when EVERY break is CRLF: forcing
 * "\r\n" on a mixed file would stop its bare "\n" breaks from splitting lines.
 */
export const isCrlf = (text: string): boolean => text.includes("\r\n") && !/(^|[^\r])\n/.test(text);
