# Worst-Case UI & Parser Stress Fixture

## International Names, Long Identifiers & Unbreakable Strings

- Lead Architect: **Aleksandra Wiśniewska-Kowalczyk**
- Contact Email: `bartholomew.fitzgerald@northwind-industries-holdings.example.com`
- Vietnamese Diacritics: Đặng Thị Ngọc Hân
- CJK (Simplified Chinese): 王秀英
- RTL Arabic: نور الهدى عبد الرحمن
- ZWJ Emoji Sequence: 👩🏽‍💻 Priya
- Unbreakable Long URL: https://sub.northwind-industries-holdings.example.com/api/v4/organizations/aleksandra-wisniewska-kowalczyk/workspaces/2026-q4-audit-reports/artifacts/sha256-9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08/download?token=eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkFsZWtzYW5kcmEifQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c

## Security & XSS Stress

Literal script tag must remain text: <script>alert(1)</script>

Inline HTML payload: <img src=x onerror=alert('xss')> and [Click XSS](javascript:alert(1)) and [Data XSS](data:text/html,<script>alert(1)</script>)

## Deeply Nested Lists & Task Items

- [ ] Level 0 root task for Aleksandra Wiśniewska-Kowalczyk
  - [x] Level 1 nested task for Đặng Thị Ngọc Hân
    - [ ] Level 2 nested task for 王秀英
      - [X] Level 3 nested task for نور الهدى عبد الرحمن
        - [ ] Level 4 nested task for 👩🏽‍💻 Priya
          - Level 5 unordered bullet
            - Level 6 unordered bullet
              - Level 7 unordered bullet

## Wide 10-Column Table

| Col1 | Col2 | Col3 | Col4 | Col5 | Col6 | Col7 | Col8 | Col9 | Col10 |
|:-----|:----:|-----:|------|:-----|:----:|-----:|------|:-----|:-----:|
| Aleksandra Wiśniewska-Kowalczyk | Đặng Thị Ngọc Hân | 王秀英 | نور الهدى عبد الرحمن | 👩🏽‍💻 Priya | `bartholomew.fitzgerald@northwind-industries-holdings.example.com` | **Bold** | *Italic* | ~~Strike~~ | <script>alert(1)</script> |
| Row2-A | Row2-B | Row2-C | Row2-D | Row2-E | `a|b` pipe | [Safe](https://example.com) | [Bad](javascript:void(0)) | Escaped \| Pipe | 999,999,999 |

## 200-Row Stress Table

| Row | Owner | Status | Metric |
|----:|:------|:------:|-------:|
| 1 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 137 |
| 2 | Đặng Thị Ngọc Hân | **OK** | 274 |
| 3 | 王秀英 | *PENDING* | 411 |
| 4 | نور الهدى عبد الرحمن | **OK** | 548 |
| 5 | 👩🏽‍💻 Priya | *PENDING* | 685 |
| 6 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 822 |
| 7 | Đặng Thị Ngọc Hân | *PENDING* | 959 |
| 8 | 王秀英 | **OK** | 1096 |
| 9 | نور الهدى عبد الرحمن | *PENDING* | 1233 |
| 10 | 👩🏽‍💻 Priya | **OK** | 1370 |
| 11 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 1507 |
| 12 | Đặng Thị Ngọc Hân | **OK** | 1644 |
| 13 | 王秀英 | *PENDING* | 1781 |
| 14 | نور الهدى عبد الرحمن | **OK** | 1918 |
| 15 | 👩🏽‍💻 Priya | *PENDING* | 2055 |
| 16 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 2192 |
| 17 | Đặng Thị Ngọc Hân | *PENDING* | 2329 |
| 18 | 王秀英 | **OK** | 2466 |
| 19 | نور الهدى عبد الرحمن | *PENDING* | 2603 |
| 20 | 👩🏽‍💻 Priya | **OK** | 2740 |
| 21 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 2877 |
| 22 | Đặng Thị Ngọc Hân | **OK** | 3014 |
| 23 | 王秀英 | *PENDING* | 3151 |
| 24 | نور الهدى عبد الرحمن | **OK** | 3288 |
| 25 | 👩🏽‍💻 Priya | *PENDING* | 3425 |
| 26 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 3562 |
| 27 | Đặng Thị Ngọc Hân | *PENDING* | 3699 |
| 28 | 王秀英 | **OK** | 3836 |
| 29 | نور الهدى عبد الرحمن | *PENDING* | 3973 |
| 30 | 👩🏽‍💻 Priya | **OK** | 4110 |
| 31 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 4247 |
| 32 | Đặng Thị Ngọc Hân | **OK** | 4384 |
| 33 | 王秀英 | *PENDING* | 4521 |
| 34 | نور الهدى عبد الرحمن | **OK** | 4658 |
| 35 | 👩🏽‍💻 Priya | *PENDING* | 4795 |
| 36 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 4932 |
| 37 | Đặng Thị Ngọc Hân | *PENDING* | 5069 |
| 38 | 王秀英 | **OK** | 5206 |
| 39 | نور الهدى عبد الرحمن | *PENDING* | 5343 |
| 40 | 👩🏽‍💻 Priya | **OK** | 5480 |
| 41 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 5617 |
| 42 | Đặng Thị Ngọc Hân | **OK** | 5754 |
| 43 | 王秀英 | *PENDING* | 5891 |
| 44 | نور الهدى عبد الرحمن | **OK** | 6028 |
| 45 | 👩🏽‍💻 Priya | *PENDING* | 6165 |
| 46 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 6302 |
| 47 | Đặng Thị Ngọc Hân | *PENDING* | 6439 |
| 48 | 王秀英 | **OK** | 6576 |
| 49 | نور الهدى عبد الرحمن | *PENDING* | 6713 |
| 50 | 👩🏽‍💻 Priya | **OK** | 6850 |
| 51 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 6987 |
| 52 | Đặng Thị Ngọc Hân | **OK** | 7124 |
| 53 | 王秀英 | *PENDING* | 7261 |
| 54 | نور الهدى عبد الرحمن | **OK** | 7398 |
| 55 | 👩🏽‍💻 Priya | *PENDING* | 7535 |
| 56 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 7672 |
| 57 | Đặng Thị Ngọc Hân | *PENDING* | 7809 |
| 58 | 王秀英 | **OK** | 7946 |
| 59 | نور الهدى عبد الرحمن | *PENDING* | 8083 |
| 60 | 👩🏽‍💻 Priya | **OK** | 8220 |
| 61 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 8357 |
| 62 | Đặng Thị Ngọc Hân | **OK** | 8494 |
| 63 | 王秀英 | *PENDING* | 8631 |
| 64 | نور الهدى عبد الرحمن | **OK** | 8768 |
| 65 | 👩🏽‍💻 Priya | *PENDING* | 8905 |
| 66 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 9042 |
| 67 | Đặng Thị Ngọc Hân | *PENDING* | 9179 |
| 68 | 王秀英 | **OK** | 9316 |
| 69 | نور الهدى عبد الرحمن | *PENDING* | 9453 |
| 70 | 👩🏽‍💻 Priya | **OK** | 9590 |
| 71 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 9727 |
| 72 | Đặng Thị Ngọc Hân | **OK** | 9864 |
| 73 | 王秀英 | *PENDING* | 10001 |
| 74 | نور الهدى عبد الرحمن | **OK** | 10138 |
| 75 | 👩🏽‍💻 Priya | *PENDING* | 10275 |
| 76 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 10412 |
| 77 | Đặng Thị Ngọc Hân | *PENDING* | 10549 |
| 78 | 王秀英 | **OK** | 10686 |
| 79 | نور الهدى عبد الرحمن | *PENDING* | 10823 |
| 80 | 👩🏽‍💻 Priya | **OK** | 10960 |
| 81 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 11097 |
| 82 | Đặng Thị Ngọc Hân | **OK** | 11234 |
| 83 | 王秀英 | *PENDING* | 11371 |
| 84 | نور الهدى عبد الرحمن | **OK** | 11508 |
| 85 | 👩🏽‍💻 Priya | *PENDING* | 11645 |
| 86 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 11782 |
| 87 | Đặng Thị Ngọc Hân | *PENDING* | 11919 |
| 88 | 王秀英 | **OK** | 12056 |
| 89 | نور الهدى عبد الرحمن | *PENDING* | 12193 |
| 90 | 👩🏽‍💻 Priya | **OK** | 12330 |
| 91 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 12467 |
| 92 | Đặng Thị Ngọc Hân | **OK** | 12604 |
| 93 | 王秀英 | *PENDING* | 12741 |
| 94 | نور الهدى عبد الرحمن | **OK** | 12878 |
| 95 | 👩🏽‍💻 Priya | *PENDING* | 13015 |
| 96 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 13152 |
| 97 | Đặng Thị Ngọc Hân | *PENDING* | 13289 |
| 98 | 王秀英 | **OK** | 13426 |
| 99 | نور الهدى عبد الرحمن | *PENDING* | 13563 |
| 100 | 👩🏽‍💻 Priya | **OK** | 13700 |
| 101 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 13837 |
| 102 | Đặng Thị Ngọc Hân | **OK** | 13974 |
| 103 | 王秀英 | *PENDING* | 14111 |
| 104 | نور الهدى عبد الرحمن | **OK** | 14248 |
| 105 | 👩🏽‍💻 Priya | *PENDING* | 14385 |
| 106 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 14522 |
| 107 | Đặng Thị Ngọc Hân | *PENDING* | 14659 |
| 108 | 王秀英 | **OK** | 14796 |
| 109 | نور الهدى عبد الرحمن | *PENDING* | 14933 |
| 110 | 👩🏽‍💻 Priya | **OK** | 15070 |
| 111 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 15207 |
| 112 | Đặng Thị Ngọc Hân | **OK** | 15344 |
| 113 | 王秀英 | *PENDING* | 15481 |
| 114 | نور الهدى عبد الرحمن | **OK** | 15618 |
| 115 | 👩🏽‍💻 Priya | *PENDING* | 15755 |
| 116 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 15892 |
| 117 | Đặng Thị Ngọc Hân | *PENDING* | 16029 |
| 118 | 王秀英 | **OK** | 16166 |
| 119 | نور الهدى عبد الرحمن | *PENDING* | 16303 |
| 120 | 👩🏽‍💻 Priya | **OK** | 16440 |
| 121 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 16577 |
| 122 | Đặng Thị Ngọc Hân | **OK** | 16714 |
| 123 | 王秀英 | *PENDING* | 16851 |
| 124 | نور الهدى عبد الرحمن | **OK** | 16988 |
| 125 | 👩🏽‍💻 Priya | *PENDING* | 17125 |
| 126 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 17262 |
| 127 | Đặng Thị Ngọc Hân | *PENDING* | 17399 |
| 128 | 王秀英 | **OK** | 17536 |
| 129 | نور الهدى عبد الرحمن | *PENDING* | 17673 |
| 130 | 👩🏽‍💻 Priya | **OK** | 17810 |
| 131 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 17947 |
| 132 | Đặng Thị Ngọc Hân | **OK** | 18084 |
| 133 | 王秀英 | *PENDING* | 18221 |
| 134 | نور الهدى عبد الرحمن | **OK** | 18358 |
| 135 | 👩🏽‍💻 Priya | *PENDING* | 18495 |
| 136 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 18632 |
| 137 | Đặng Thị Ngọc Hân | *PENDING* | 18769 |
| 138 | 王秀英 | **OK** | 18906 |
| 139 | نور الهدى عبد الرحمن | *PENDING* | 19043 |
| 140 | 👩🏽‍💻 Priya | **OK** | 19180 |
| 141 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 19317 |
| 142 | Đặng Thị Ngọc Hân | **OK** | 19454 |
| 143 | 王秀英 | *PENDING* | 19591 |
| 144 | نور الهدى عبد الرحمن | **OK** | 19728 |
| 145 | 👩🏽‍💻 Priya | *PENDING* | 19865 |
| 146 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 20002 |
| 147 | Đặng Thị Ngọc Hân | *PENDING* | 20139 |
| 148 | 王秀英 | **OK** | 20276 |
| 149 | نور الهدى عبد الرحمن | *PENDING* | 20413 |
| 150 | 👩🏽‍💻 Priya | **OK** | 20550 |
| 151 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 20687 |
| 152 | Đặng Thị Ngọc Hân | **OK** | 20824 |
| 153 | 王秀英 | *PENDING* | 20961 |
| 154 | نور الهدى عبد الرحمن | **OK** | 21098 |
| 155 | 👩🏽‍💻 Priya | *PENDING* | 21235 |
| 156 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 21372 |
| 157 | Đặng Thị Ngọc Hân | *PENDING* | 21509 |
| 158 | 王秀英 | **OK** | 21646 |
| 159 | نور الهدى عبد الرحمن | *PENDING* | 21783 |
| 160 | 👩🏽‍💻 Priya | **OK** | 21920 |
| 161 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 22057 |
| 162 | Đặng Thị Ngọc Hân | **OK** | 22194 |
| 163 | 王秀英 | *PENDING* | 22331 |
| 164 | نور الهدى عبد الرحمن | **OK** | 22468 |
| 165 | 👩🏽‍💻 Priya | *PENDING* | 22605 |
| 166 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 22742 |
| 167 | Đặng Thị Ngọc Hân | *PENDING* | 22879 |
| 168 | 王秀英 | **OK** | 23016 |
| 169 | نور الهدى عبد الرحمن | *PENDING* | 23153 |
| 170 | 👩🏽‍💻 Priya | **OK** | 23290 |
| 171 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 23427 |
| 172 | Đặng Thị Ngọc Hân | **OK** | 23564 |
| 173 | 王秀英 | *PENDING* | 23701 |
| 174 | نور الهدى عبد الرحمن | **OK** | 23838 |
| 175 | 👩🏽‍💻 Priya | *PENDING* | 23975 |
| 176 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 24112 |
| 177 | Đặng Thị Ngọc Hân | *PENDING* | 24249 |
| 178 | 王秀英 | **OK** | 24386 |
| 179 | نور الهدى عبد الرحمن | *PENDING* | 24523 |
| 180 | 👩🏽‍💻 Priya | **OK** | 24660 |
| 181 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 24797 |
| 182 | Đặng Thị Ngọc Hân | **OK** | 24934 |
| 183 | 王秀英 | *PENDING* | 25071 |
| 184 | نور الهدى عبد الرحمن | **OK** | 25208 |
| 185 | 👩🏽‍💻 Priya | *PENDING* | 25345 |
| 186 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 25482 |
| 187 | Đặng Thị Ngọc Hân | *PENDING* | 25619 |
| 188 | 王秀英 | **OK** | 25756 |
| 189 | نور الهدى عبد الرحمن | *PENDING* | 25893 |
| 190 | 👩🏽‍💻 Priya | **OK** | 26030 |
| 191 | Aleksandra Wiśniewska-Kowalczyk | *PENDING* | 26167 |
| 192 | Đặng Thị Ngọc Hân | **OK** | 26304 |
| 193 | 王秀英 | *PENDING* | 26441 |
| 194 | نور الهدى عبد الرحمن | **OK** | 26578 |
| 195 | 👩🏽‍💻 Priya | *PENDING* | 26715 |
| 196 | Aleksandra Wiśniewska-Kowalczyk | **OK** | 26852 |
| 197 | Đặng Thị Ngọc Hân | *PENDING* | 26989 |
| 198 | 王秀英 | **OK** | 27126 |
| 199 | نور الهدى عبد الرحمن | *PENDING* | 27263 |
| 200 | 👩🏽‍💻 Priya | **OK** | 27400 |

## Long Unbroken Code Line

```text
UNBROKEN_TOKEN_ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789
```

## Empty & Malformed Edge Cases

Unclosed **bold and *italic and ~~strike and `code and [broken link](https://example.com

Intraword underscores: foo_bar_baz_qux and bartholomew_fitzgerald_test

Many stars: ****************************************

Many backticks: ````````````````````

>
>> Nested quote after empty quote

```unclosed
This fenced code block reaches EOF without a closing fence.
