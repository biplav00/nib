export const canOverwrite = (disk: string | null, loaded: string, confirmed: boolean): boolean =>
  disk === null || disk === loaded || confirmed;

export const isCrlf = (text: string): boolean => text.includes("\r\n") && !/(^|[^\r])\n/.test(text);
