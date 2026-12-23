// Counts its own presses, which it loses when its page loads again.
export default function count(root) {
  const button = document.createElement("button");
  let presses = 0;
  button.textContent = "0";
  button.onclick = () => (button.textContent = String(++presses));
  root.append(button);
}
