import { useEffect, useState } from "react";
import { api } from "@/api";

/** How passwords and tokens are kept on disk, in words. */
export function useProtection(): { safe: boolean | null; text: string } {
  const [why, setWhy] = useState<string | null | undefined>();
  useEffect(() => { let gone = false; void api.unprotected().then((w) => { if (!gone) setWhy(w); }, (e) => { if (!gone) setWhy(String(e)); }); return () => { gone = true; }; }, []);
  if (why === undefined) return { safe: null, text: "" };
  return why === null ? { safe: true, text: "They are encrypted on this Mac. The key is in your Keychain." } : { safe: false, text: `They are not encrypted, because the Keychain could not be used: ${why.replace(/\.$/, "")}. Only your macOS account can read the file.` };
}
