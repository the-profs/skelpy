// A chart drawn by code Skelpy does not write: a bar for each point, which gives `pick` with its day when pressed. It
// also says what it can reach of the page it is on, which a check in a browser reads: nothing.
export default function chart(root, props, emit) {
  const reach = document.createElement("p");
  reach.className = "reach";
  const bars = document.createElement("div");
  root.append(bars, reach);
  const tries = [];
  try {
    tries.push(`page ${parent.document ? "read" : "not read"}`);
  } catch {
    tries.push("page not read");
  }
  try {
    tries.push(`storage ${localStorage.length >= 0 ? "read" : "not read"}`);
  } catch {
    tries.push("storage not read");
  }
  fetch("/").then(() => {
    reach.textContent = `${tries.join(", ")}, server reached`;
  }, () => {
    reach.textContent = `${tries.join(", ")}, server not reached`;
  });
  const draw = (given) => {
    bars.textContent = "";
    for (const point of given.points) {
      const bar = document.createElement("button");
      bar.className = "bar";
      bar.textContent = `${point.day}: ${point.sold}`;
      bar.onclick = () => emit("pick", point.day);
      bars.append(bar);
    }
    const wrong = document.createElement("button");
    wrong.className = "wrong";
    wrong.textContent = "wrong kind";
    wrong.onclick = () => emit("pick", "not a day");
    bars.append(wrong);
  };
  draw(props);
  return { update: draw };
}
