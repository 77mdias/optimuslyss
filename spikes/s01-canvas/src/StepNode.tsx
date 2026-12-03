import { memo } from "react";
import { Handle, Position, useStore, type NodeProps } from "@xyflow/react";
import type { StepNode as StepNodeType } from "./graph";
import { config } from "./config";

const lowZoom = (s: { transform: [number, number, number] }) => s.transform[2] < 0.5;

function StepNodeImpl({ data }: NodeProps<StepNodeType>) {
  // Ladder step 1: below 50% zoom the node is a bare box. The selector returns a boolean,
  // so nodes re-render only when the zoom crosses the threshold, not on every zoom frame.
  const simple = useStore(lowZoom) && config.ladder >= 1;
  if (simple) return <div className="step step--lod" />;
  return (
    <div className="step">
      <Handle type="target" position={Position.Left} id="in-0" style={{ top: "33%" }} />
      <Handle type="target" position={Position.Left} id="in-1" style={{ top: "66%" }} />
      <span className="step__icon" aria-hidden="true">
        {data.icon}
      </span>
      <div className="step__text">
        <div className="step__title">{data.title}</div>
        <div className="step__kind">{data.kind}</div>
      </div>
      <Handle type="source" position={Position.Right} id="out-0" style={{ top: "33%" }} />
      <Handle type="source" position={Position.Right} id="out-1" style={{ top: "66%" }} />
    </div>
  );
}

export const StepNode = memo(StepNodeImpl);
