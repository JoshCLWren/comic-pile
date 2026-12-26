# App shell

**Routes:** every signed-in route.

## MQA-SHELL-001: Comic cover wall behind every signed-in page

**Setup:** Signed-in QA account with at least one owned comic cover.

**Test:** Visit Roll, My Comics, Reading Lists, History, Reading Stats, Creators, Search, More, Settings and Glossary at 390px and 1440px. Move between pages without reloading. Open a navigation menu and a dialog. Use the pause control on More and Reading Stats, then navigate to another page.

**Expected:** One decorative cover wall stays mounted behind all page content on every route, at the lowest layer, never above navigation, menus or dialogs. It never intercepts pointer or keyboard input and is hidden from screen readers. Text and controls remain readable and usable over it. Moving between pages neither remounts nor flashes the wall, and the cover list is read once per signed-in session, not once per page. Reduced motion stops rotation; pause freezes the same wall and stays in effect across pages.
