---
layout: page
title: Handbook · Handbuch · Manuale
search: false
---

<script setup>
import { onMounted } from "vue";
import { withBase } from "vitepress";

onMounted(() => {
  const own = navigator.language.slice(0, 2).toLowerCase();
  const lang = ["de", "it"].includes(own) ? own : "en";
  // Ersetzen statt weiterleiten: „Zurück“ führt sonst wieder hierher.
  location.replace(withBase(`/${lang}/`));
});
</script>

<div style="max-width:40rem;margin:4rem auto;padding:0 1.5rem;text-align:center;font-size:1.2rem">
  <p>hamterm</p>
  <p><a :href="withBase('/de/')">Handbuch auf Deutsch</a></p>
  <p><a :href="withBase('/en/')">Handbook in English</a></p>
  <p><a :href="withBase('/it/')">Manuale in italiano</a></p>
</div>
