import { api } from "./base.js";

const form = document.querySelector("form");
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await api("/login", { password: form.querySelector("input").value });
    location.href = "/";
  } catch (error) {
    form.querySelector(".wrong").textContent = error.message;
  }
});
