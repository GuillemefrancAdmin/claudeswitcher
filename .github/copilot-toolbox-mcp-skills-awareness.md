# GitHub Copilot Toolbox — MCP & Skills awareness

_Generated: 2026-11-25T01:47:08.360Z_

## How to use this report

- **Saved copy:** This file is **`.github/copilot-toolbox-mcp-skills-awareness.md`** — refreshed whenever the toolbox runs an MCP & Skills scan (including on workspace open when auto-scan is enabled). It is meant for **Copilot workspace context** together with `.github/copilot-instructions.md` (which gets a shorter replaceable summary when auto-merge is on).
- **MCP:** Lists **configured** servers from `mcp.json`. **Live tool use** still requires **Copilot Chat → Agent** with those servers **trusted/started** in the MCP tools UI.
- **Skills:** **On-disk** folders with `SKILL.md`. Copilot does not auto-load them; attach `SKILL.md` or paths in chat when useful.
- **Task routing:** When the user’s request matches a server’s purpose (e.g. Confluence → Confluence/Atlassian MCP), prefer that **server id** from the tables below.

---

## MCP — workspace

Workspace `mcp.json` _(folder: claudeswitcher)_

- **d:\Github\claudeswitcher\.vscode\mcp.json** — _File missing_

_No active workspace servers in mcp.json._

## MCP — user profile

- **C:\Users\guill\AppData\Roaming\Code\User\mcp.json** — _File exists — no servers defined_

_No active user-scoped servers in mcp.json._

## Skills (local `SKILL.md` folders)

### Project-scoped

- **openspec-apply-change** — `d:\Github\claudeswitcher\.agents\skills\openspec-apply-change`
  - Implement tasks from an OpenSpec change. Use when the user wants to start implementing, continue implementation, or work through tasks. Also use when the user says "openspec apply", "opsx apply", or "openspec implement".

- **openspec-archive-change** — `d:\Github\claudeswitcher\.agents\skills\openspec-archive-change`
  - Archive a completed OpenSpec change in the experimental workflow. Use when the user wants to finalize and archive a change after implementation is complete. Also use when the user says "openspec archive" or "opsx archive

- **openspec-explore** — `d:\Github\claudeswitcher\.agents\skills\openspec-explore`
  - Enter OpenSpec explore mode - a thinking partner for exploring ideas, investigating problems, and clarifying requirements in a project that uses OpenSpec. Use when the user wants to think through something before or duri

- **openspec-propose** — `d:\Github\claudeswitcher\.agents\skills\openspec-propose`
  - Propose a new OpenSpec change with all artifacts generated in one step. Use when the user wants to quickly describe what they want to build and get a complete proposal with design, specs, and tasks ready for implementati

- **openspec-sync-specs** — `d:\Github\claudeswitcher\.agents\skills\openspec-sync-specs`
  - Sync delta specs from an OpenSpec change to main specs. Use when the user wants to update main specs with changes from a delta spec, without archiving the change. Also use when the user says "openspec sync" or "opsx sync

- **openspec-update-change** — `d:\Github\claudeswitcher\.agents\skills\openspec-update-change`
  - Update an OpenSpec change by revising its existing planning artifacts and keeping them coherent with one another. Use when the user wants to revise a change's plan, fold new decisions into it, or reconcile its artifacts 

### User-scoped

- **deploy-to-vercel** — `C:\Users\guill\.agents\skills\deploy-to-vercel`
  - Deploy applications and websites to Vercel. Use when the user requests deployment actions like "deploy my app", "deploy and give me the link", "push this live", or "create a preview deployment".

- **find-skills** — `C:\Users\guill\.agents\skills\find-skills`
  - Helps users discover and install agent skills when they ask questions like "how do I do X", "find a skill for X", "is there a skill that can...", or express interest in extending capabilities. This skill should be used w

- **vercel-cli-with-tokens** — `C:\Users\guill\.agents\skills\vercel-cli-with-tokens`
  - Deploy and manage projects on Vercel using token-based authentication. Use when working with Vercel CLI using access tokens rather than interactive login — e.g. "deploy to vercel", "set up vercel", "add environment varia

- **vercel-composition-patterns** — `C:\Users\guill\.agents\skills\vercel-composition-patterns`
  - React composition patterns that scale. Use when refactoring components with

- **vercel-optimize** — `C:\Users\guill\.agents\skills\vercel-optimize`
  - Use for Vercel cost and performance optimization on deployed projects, especially Next.js, SvelteKit, Nuxt, and limited Astro apps. Collect Vercel metrics, usage, project config, and code scan results first; investigate 

- **vercel-react-best-practices** — `C:\Users\guill\.agents\skills\vercel-react-best-practices`
  - React and Next.js performance optimization guidelines from Vercel Engineering. This skill should be used when writing, reviewing, or refactoring React/Next.js code to ensure optimal performance patterns. Triggers on task

- **vercel-react-native-skills** — `C:\Users\guill\.agents\skills\vercel-react-native-skills`
  - React Native and Expo best practices for building performant mobile apps. Use

- **vercel-react-view-transitions** — `C:\Users\guill\.agents\skills\vercel-react-view-transitions`
  - Guide for implementing smooth, native-feeling animations using React's View Transition API (`<ViewTransition>` component, `addTransitionType`, and CSS view transition pseudo-elements). Use this skill whenever the user wa

- **web-design-guidelines** — `C:\Users\guill\.agents\skills\web-design-guidelines`
  - Review UI code for Web Interface Guidelines compliance. Use when asked to "review my UI", "check accessibility", "audit design", "review UX", or "check my site against best practices".

- **writing-guidelines** — `C:\Users\guill\.agents\skills\writing-guidelines`
  - Review docs/prose for Writing Guidelines compliance. Use when asked to "review my docs", "check writing style", "audit prose", "review docs voice and tone", or "check this page against the writing handbook".

---

## Suggested next steps

- **MCP:** Command Palette → `MCP: List Servers` (or this extension’s hub **MCP** tab) → start/trust servers in **Copilot Chat → Agent → tools**.
- **Edit config:** `MCP: Open Workspace Folder MCP Configuration` / `MCP: Open User Configuration`.
- **Refresh this report:** run **Intelligence — scan MCP & Skills awareness** again after changing `mcp.json` or adding skills.

_Report from GitHub Copilot Toolbox extension._
