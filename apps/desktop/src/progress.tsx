import type { Activity } from "./generated";
import { messages } from "./messages";

const text = messages.evidence;

/** O trabalho que está a correr, e o que se pode fazer entretanto. */
export function Progress({ activity }: { activity: Activity }) {
  const { name, running } = text.activities[activity.kind];
  return (
    <p>
      <progress max={100} value={activity.percent} aria-label={name} />{" "}
      {running(activity.percent)}{" "}
      {activity.kind === "IDENTIFICATION" || activity.kind === "DOCUMENTS" || activity.kind === "COMPARISON"
        ? text.identify.waits
        : text.keepOpen}
    </p>
  );
}
