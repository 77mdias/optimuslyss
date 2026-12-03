import { useState } from "react";
import { createRoot } from "react-dom/client";
import { ReactFlow, ReactFlowProvider, applyNodeChanges, type ReactFlowInstance } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import "./style.css";
import { makeGraph, type StepNode as StepNodeType } from "./graph";
import { StepNode } from "./StepNode";
import { EdgeCanvas } from "./EdgeCanvas";
import { runBench } from "./bench";
import { config } from "./config";

const nodeTypes = { step: StepNode };
const graph = makeGraph();
const canvasEdges = config.ladder >= 3;
let started = false;

declare global {
  interface Window {
    __s01Result?: unknown;
    __TAURI_INTERNALS__?: unknown;
  }
}

// Chrome (Playwright) polls window.__s01Result; Tauri writes the file and exits.
async function finish(result: unknown) {
  window.__s01Result = result;
  if (window.__TAURI_INTERNALS__) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("finish", { json: JSON.stringify(result) });
  }
}

function onInit(rf: ReactFlowInstance<StepNodeType>) {
  if (started) return;
  started = true;
  runBench(rf as unknown as ReactFlowInstance).then(finish, (e: unknown) => finish({ error: String(e) }));
}

function App() {
  const [nodes, setNodes] = useState<StepNodeType[]>(graph.nodes);
  return (
    <ReactFlowProvider>
      <div style={{ position: "relative", width: "100%", height: "100%" }}>
        {canvasEdges && <EdgeCanvas edges={graph.edges} />}
        <ReactFlow<StepNodeType>
          nodes={nodes}
          edges={canvasEdges ? [] : graph.edges}
          nodeTypes={nodeTypes}
          onNodesChange={(changes) => setNodes((ns) => applyNodeChanges(changes, ns))}
          onlyRenderVisibleElements={config.ladder >= 2}
          minZoom={0.1}
          maxZoom={2}
          fitView
          onInit={onInit}
        />
      </div>
    </ReactFlowProvider>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
