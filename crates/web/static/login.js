import { api } from "./base.js";

document.documentElement.dataset.theme = localStorage.getItem("theme") ?? "light";
const form = document.querySelector("form");
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await api("/login", { name: form.querySelector("#name").value, password: form.querySelector("#password").value });
    location.href = "/";
  } catch (error) {
    form.querySelector(".wrong").textContent = error.message;
  }
});
