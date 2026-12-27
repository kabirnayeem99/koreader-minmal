/*
 * Writes src/unicode_tables.rs from GLib's generated gunichartables.h, so that
 * case folding matches the GLib the original sdcv is linked with (2.82.1).
 *
 *   cc -I <glib-source>/glib gen_unicode_tables.c -o gen && ./gen > ../src/unicode_tables.rs
 */
#include <stdio.h>
#include <string.h>

typedef char gchar;
typedef short gint16;
typedef unsigned short guint16;
typedef unsigned int gunichar;

enum {
    G_UNICODE_CONTROL, G_UNICODE_FORMAT, G_UNICODE_UNASSIGNED, G_UNICODE_PRIVATE_USE,
    G_UNICODE_SURROGATE, G_UNICODE_LOWERCASE_LETTER, G_UNICODE_MODIFIER_LETTER,
    G_UNICODE_OTHER_LETTER, G_UNICODE_TITLECASE_LETTER, G_UNICODE_UPPERCASE_LETTER,
    G_UNICODE_SPACING_MARK, G_UNICODE_ENCLOSING_MARK, G_UNICODE_NON_SPACING_MARK
};
#define G_UNICODE_DECIMAL_NUMBER 13
#define G_UNICODE_LETTER_NUMBER 14
#define G_UNICODE_OTHER_NUMBER 15
#define G_UNICODE_CONNECT_PUNCTUATION 16
#define G_UNICODE_DASH_PUNCTUATION 17
#define G_UNICODE_CLOSE_PUNCTUATION 18
#define G_UNICODE_FINAL_PUNCTUATION 19
#define G_UNICODE_INITIAL_PUNCTUATION 20
#define G_UNICODE_OTHER_PUNCTUATION 21
#define G_UNICODE_OPEN_PUNCTUATION 22
#define G_UNICODE_CURRENCY_SYMBOL 23
#define G_UNICODE_MODIFIER_SYMBOL 24
#define G_UNICODE_MATH_SYMBOL 25
#define G_UNICODE_OTHER_SYMBOL 26
#define G_UNICODE_LINE_SEPARATOR 27
#define G_UNICODE_PARAGRAPH_SEPARATOR 28
#define G_UNICODE_SPACE_SEPARATOR 29

#include "gunichartables.h"

/* The lookup macros of guniprop.c. */
#define ATTR_TABLE(Page) (((Page) <= G_UNICODE_LAST_PAGE_PART1) \
    ? attr_table_part1[Page] : attr_table_part2[(Page) - 0xe00])
#define ATTTABLE(Page, Char) \
    ((ATTR_TABLE(Page) == G_UNICODE_MAX_TABLE_INDEX) ? 0 : (attr_data[ATTR_TABLE(Page)][Char]))
#define TTYPE(Table, Page, Char) ((Table[Page] >= G_UNICODE_MAX_TABLE_INDEX) \
    ? (Table[Page] - G_UNICODE_MAX_TABLE_INDEX) : (type_data[Table[Page]][Char]))

static int type_of(gunichar c)
{
    if (c <= G_UNICODE_LAST_CHAR_PART1)
        return TTYPE(type_table_part1, c >> 8, c & 0xff);
    if (c >= 0xe0000 && c <= G_UNICODE_LAST_CHAR)
        return TTYPE(type_table_part2, (c - 0xe0000) >> 8, c & 0xff);
    return G_UNICODE_UNASSIGNED;
}

static gunichar decode(const char *p)
{
    const unsigned char *s = (const unsigned char *)p;
    if (s[0] < 0x80) return s[0];
    if (s[0] < 0xe0) return (s[0] & 0x1f) << 6 | (s[1] & 0x3f);
    if (s[0] < 0xf0) return (s[0] & 0x0f) << 12 | (s[1] & 0x3f) << 6 | (s[2] & 0x3f);
    return (s[0] & 0x07) << 18 | (s[1] & 0x3f) << 12 | (s[2] & 0x3f) << 6 | (s[3] & 0x3f);
}

static int title_row(gunichar c)
{
    for (unsigned i = 0; i < sizeof title_table / sizeof title_table[0]; ++i)
        if (title_table[i][0] == c)
            return (int)i;
    return -1;
}

/* output_special_case() of guniprop.c: which string of a special entry to use. */
static const char *special(gunichar val, int type, int which)
{
    const char *p = special_case_table + (val - 0x1000000);
    if (type != G_UNICODE_TITLECASE_LETTER) {
        unsigned char lead = *p;
        p += lead < 0x80 ? 1 : lead < 0xe0 ? 2 : lead < 0xf0 ? 3 : 4;
    }
    if (which == 1)
        p += strlen(p) + 1;
    return p;
}

static void print_string(const char *s)
{
    printf("\"");
    while (*s) {
        gunichar c = decode(s);
        printf("\\u{%x}", c);
        s += c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
    }
    printf("\"");
}

static void encode(gunichar c, char *out)
{
    int n = c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
    static const int lead[] = { 0, 0, 0xc0, 0xe0, 0xf0 };
    for (int i = n - 1; i > 0; --i, c >>= 6)
        out[i] = (char)(0x80 | (c & 0x3f));
    out[0] = (char)(n == 1 ? c : lead[n] | c);
    out[n] = 0;
}

/*
 * What g_utf8_strup (upper) or g_utf8_strdown writes for one character. The
 * first character of a lowercase entry is also what g_unichar_tolower() gives.
 */
static void string_table(const char *name, int upper)
{
    printf("pub(crate) static %s: &[(u32, &str)] = &[\n", name);
    for (gunichar c = 1; c <= G_UNICODE_LAST_CHAR; ++c) {
        int t = type_of(c);
        int cased = t == G_UNICODE_TITLECASE_LETTER
            || t == (upper ? G_UNICODE_LOWERCASE_LETTER : G_UNICODE_UPPERCASE_LETTER);
        char own[8], mapped[32];
        if (!cased)
            continue;
        gunichar val = ATTTABLE(c >> 8, c & 0xff);
        if (val >= 0x1000000) {
            strcpy(mapped, special(val, t, upper && t == G_UNICODE_TITLECASE_LETTER));
        } else {
            if (t == G_UNICODE_TITLECASE_LETTER && title_row(c) >= 0)
                val = title_table[title_row(c)][upper ? 1 : 2];
            encode(val ? val : c, mapped);
        }
        encode(c, own);
        if (strcmp(own, mapped) != 0) {
            printf("    (0x%x, ", c);
            print_string(mapped);
            printf("),\n");
        }
    }
    printf("];\n\n");
}

static void ranges(const char *name, unsigned types)
{
    gunichar start = 0;
    int inside = 0;
    printf("pub(crate) static %s: &[(u32, u32)] = &[\n", name);
    for (gunichar c = 0; c <= G_UNICODE_LAST_CHAR + 1; ++c) {
        int member = c <= G_UNICODE_LAST_CHAR && (types >> type_of(c) & 1);
        if (member && !inside)
            start = c;
        if (!member && inside)
            printf("    (0x%x, 0x%x),\n", start, c - 1);
        inside = member;
    }
    printf("];\n");
}

int main(void)
{
    printf("// Generated by tools/gen_unicode_tables.c from GLib 2.82.1 (Unicode %s).\n",
           G_UNICODE_DATA_VERSION);
    printf("// Do not edit.\n\n");
    string_table("UPPER", 1);
    string_table("LOWER", 0);
    ranges("LETTERS", 1u << G_UNICODE_LOWERCASE_LETTER | 1u << G_UNICODE_MODIFIER_LETTER
           | 1u << G_UNICODE_OTHER_LETTER | 1u << G_UNICODE_TITLECASE_LETTER
           | 1u << G_UNICODE_UPPERCASE_LETTER);
    printf("\n");
    ranges("MARKS", 1u << G_UNICODE_SPACING_MARK | 1u << G_UNICODE_ENCLOSING_MARK
           | 1u << G_UNICODE_NON_SPACING_MARK);
    return 0;
}
