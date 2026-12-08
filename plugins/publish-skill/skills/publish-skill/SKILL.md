---
name: publish-skill
description: Prepare a reusable skill proposal and check authorised MCP submission access when the user wants to add a skill to this marketplace.
license: Apache-2.0
---

# Prepare a Skill for the Marketplace

Use the connected marketplace MCP server for every marketplace operation. Keep the user's instructions, corrections and checked results together. Do not clone a repository, run Git, call GitHub directly or install local skill files as a substitute for an MCP tool.

1. Discover the server's current tools and use `list_skills` to check for an existing skill with the same purpose. Read a relevant skill with `get_skill` before proposing a duplicate.
2. Show the public-content warning before registration or submission: this is one shared marketplace backed by a public repository. Skills, descriptions, icons and PR discussions are public. Never submit personal details, credentials or confidential material. Private storage is unsupported; stop if the user requests it.
3. Inspect the supplied skill first. Preserve its name, description, licence and attribution. If the description is missing, draft one clear sentence that states its purpose and when to use it. Ask for missing facts. Prepare usable instructions, required inputs, allowed actions and verification steps.
4. Ask for a licence if none is supplied; do not infer Apache 2.0 from the platform. Include its identifier, full licence text and required notices in the submission. Ask the user to confirm their rights to publish the skill and icon. Preserve separate icon terms where supplied.
5. Ask whether to use a supplied HTTPS image URL or attachment, create an icon with this client's image tool, or assign a server default. Create a simple monochrome icon with no text and a transparent background when the user chooses generation and the client supports it. Transfer actual bytes through supported MCP inputs. If generation or transfer is unavailable, explain this and offer the default. Never invent an upload, URL or file ID.
6. Show the final name, one-line description, shared visibility, icon and licence. Obtain confirmation of public publication and contribution rights. Call `submit_skill` only when the server advertises it and only with the user's own authenticated identity. A reader token alone grants no submission right. Let the server validate current permission. If it returns missing fields, collect them and retry the complete submission. If access is denied or the App is unavailable, explain that result without a Git or GitHub fallback.
7. Treat submission, owner review and publication as separate states. A returned PR is pending review. Only the repository owner can merge it. Publishing runs after the owner's merge. Claim publication only after the workflow succeeds and a fresh `list_skills` and `get_skill` lookup confirms the released content, icon and licence.
