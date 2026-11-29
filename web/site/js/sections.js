// Interactive landing-page sections below the hero.
import { mountLights } from "./lights.js";
import { mountRoute } from "./route.js";

mountRoute(document.getElementById("route"));
mountLights(document.getElementById("lights"));
