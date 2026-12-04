import { createRoot } from "react-dom/client";
import "./page.css";
import { AvatarOverlay } from "./AvatarOverlay";

const root = document.getElementById("root");
if (root) createRoot(root).render(<AvatarOverlay />);
