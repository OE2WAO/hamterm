---
layout: page
title: Handbook · Handbuch
search: false
---

<script setup>
import { onMounted } from "vue";
import { withBase } from "vitepress";

onMounted(() => {
  const lang = navigator.language.toLowerCase().startsWith("de") ? "de" : "en";
  // Ersetzen statt weiterleiten: „Zurück“ führt sonst wieder hierher.
  location.replace(withBase(`/${lang}/`));
});
</script>

<div style="max-width:40rem;margin:4rem auto;padding:0 1.5rem;text-align:center;font-size:1.2rem">
  <p>hamterm</p>
  <p><a :href="withBase('/de/')">Handbuch auf Deutsch</a></p>
  <p><a :href="withBase('/en/')">Handbook in English</a></p>
</div>
