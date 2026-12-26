---
layout: page
title: Handbook · Handbuch
search: false
---

<script setup>
import { onMounted } from "vue";
import { useRouter, withBase } from "vitepress";

const router = useRouter();
onMounted(() => {
  const lang = navigator.language.toLowerCase().startsWith("de") ? "de" : "en";
  router.go(withBase(`/${lang}/`));
});
</script>

<div style="max-width:40rem;margin:4rem auto;padding:0 1.5rem;text-align:center;font-size:1.2rem">
  <p>hamterm</p>
  <p><a :href="withBase('/de/')">Handbuch auf Deutsch</a></p>
  <p><a :href="withBase('/en/')">Handbook in English</a></p>
</div>
