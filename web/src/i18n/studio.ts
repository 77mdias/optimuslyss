import { addStrings } from "./index";
import { studioEn } from "./studio.en";
import { studioPt } from "./studio.pt-BR";

// Imported for its effect by the studio screens (Agentes, MCP, Auditoria): their strings load with them.
addStrings(studioPt, studioEn);
