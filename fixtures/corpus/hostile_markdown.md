---
title: Hostile Markdown Corpus
status: DRAFT
---

# Hostile Markdown Security & Parity Torture Test

> [!WARNING]
> Links below test CVE-2026-20841 neutralization.

- [Evil JS](javascript:alert(1))
- [Evil File](file:///C:/Windows/System32/cmd.exe)
- [Evil MSDT](ms-msdt:/id%20PCWDiagnostic)
- [Evil Data](data:text/html,<script>alert(1)</script>)
- [Safe HTTPS](https://example.com/docs)

<script>alert("raw-xss")</script>

Price range is $19.99 to $49.99, while inline math is $E = mc^2$.

```mermaid
graph TD
  A[Input] --> B[Sanitize]
```
