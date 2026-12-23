import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "@/components/arc/foundation.css";
import "./app.css";
import App from "./App";
import { Crash } from "./shared/Crash";
import { load } from "./store";

void load();
createRoot(document.getElementById("root")!).render(<Crash><App /></Crash>);
