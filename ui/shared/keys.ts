import type { KeyboardEvent } from "react";

/** The key belongs to an input method. WebKit ends the composition before Enter arrives, so only the old key code tells. */
export const composing = (e: KeyboardEvent) => e.nativeEvent.isComposing || e.keyCode === 229;
