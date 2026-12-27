package io.github.chlebqowy.naron

import android.graphics.RectF
import android.text.StaticLayout
import io.github.chlebqowy.naron.CarPen.Companion.tall
import io.github.chlebqowy.naron.CarPen.Companion.wide
import org.json.JSONArray
import org.json.JSONObject

fun JSONArray?.strings(): List<String> = List(this?.length() ?: 0) { this!!.getString(it) }

fun JSONArray?.objects(): List<JSONObject> = List(this?.length() ?: 0) { this!!.getJSONObject(it) }

/** What a tap on the page asks for. */
interface CarTaps {
    fun talk()
    fun press(button: Int, text: String = "")
    /** Opens a list over the chat, or closes it. */
    fun show(list: CarList?)
    fun older(page: Int)
}

/** The lists that open over the chat. */
enum class CarList { SESSIONS, PROVIDERS, MODELS, EFFORTS }

/**
 * The app's chat on the car's screen: messages, a dock of large buttons in place of the
 * composer (nobody types here), and the sidebar and menus, with the glass and
 * colours of `android-egui` (`chat.rs`, `composer.rs`, `drawer.rs`), in its units. What can be
 * tapped is larger than on a phone, and nothing moves. Every drawing collects its [targets].
 */
class CarPage(private val pen: CarPen, private val kit: CarKit, private val width: Float, private val height: Float, private val taps: CarTaps) {
    private val targets = ArrayList<Pair<RectF, () -> Unit>>()

    /** Runs what is at a point; the last drawn is on top. */
    fun tap(x: Float, y: Float) {
        targets.lastOrNull { it.first.contains(x, y) }?.second?.invoke()
    }

    private fun target(box: RectF, run: () -> Unit) {
        targets.add(RectF(box) to run)
    }

    fun draw(view: JSONObject?, blocked: String, list: CarList?, page: Int) {
        val look = Look.of(view?.optString("agent").orEmpty())
        val all = RectF(0f, 0f, width, height)
        pen.cover(look.sky, all)
        stars()
        if (blocked.isNotEmpty()) return setup(look, blocked)
        val messages = messages(view)
        val dock = dock(look, view, list)
        val ask = view?.optJSONObject("ask")
        val bottom = if (ask != null) approval(look, ask, dock.top - 8) else dock.top - 8
        val body = RectF(0f, 0f, width, if (ask == null) notice(look, view, bottom) else bottom)
        if (messages.isEmpty()) {
            if (ask == null) hero(look, body, view)
        } else {
            pen.clipped(body) { thread(look, messages, view!!.optBoolean("running") && view.optString("reply").isEmpty() && view.optString("saying").isEmpty(), body) }
        }
        if (list == null) return
        if (list == CarList.SESSIONS) {
            pen.fill(all, 0f, 0x9e03040c.toInt())
            target(all) { taps.show(null) }
            return sidebar(look, view, page)
        }
        // The dock stays in sight and in use under a menu.
        val above = RectF(0f, 0f, width, dock.top - 4)
        pen.fill(above, 0f, 0x8c03040c.toInt())
        target(above) { taps.show(null) }
        when (list) {
            CarList.PROVIDERS -> providers(look, view, dock.top - 8)
            CarList.MODELS -> models(look, view ?: return, page, dock.top - 8)
            else -> efforts(look, view ?: return, dock.top - 8)
        }
    }

    private fun stars() {
        val random = java.util.Random(7)
        repeat((width * height / 5000).toInt().coerceAtMost(120)) {
            val bright = random.nextFloat()
            pen.dot(random.nextFloat() * width, random.nextFloat() * height, 0.35f + 0.6f * bright, Ink.fade(Ink.WHITE, 0.1f + 0.45f * bright * bright))
        }
    }

    // ---- not set up ----

    /** Nothing works before Naron is set up, and that is done on the phone: there is nothing to tap. */
    private fun setup(look: Look, blocked: String) {
        val x = width / 2
        val words = pen.text(blocked, kit.sans, 18f, Ink.SECONDARY, minOf(width - 60, 420f), 4)
        val size = minOf(height - 60 - 44 - words.tall, width * 0.6f, 200f)
        var y = (height - size - 44 - words.tall) / 2
        pen.halo(x, y + size / 2, size * 0.7f, Ink.fade(look.second, 0.30f))
        pen.cover(look.planet, RectF(x - size / 2, y, x + size / 2, y + size))
        y += size
        val title = "Set up Naron first"
        pen.line(title, x - pen.width(title, kit.display, 25f) / 2, y + 20, kit.display, 25f, Ink.WHITE) { pen.gradient(it, intArrayOf(look.first, look.second), degrees = 90.0) }
        pen.draw(words, x - words.wide / 2, y + 44)
    }

    private fun status(view: JSONObject?) = view?.optString("status").orEmpty().ifEmpty { "Connecting…" }

    /** A reason in words, too long for a pill. */
    private fun problem(status: String) = status.length > 22

    private fun tint(a: Int, b: Int, strength: Float = 0.18f) = intArrayOf(Ink.fade(a, strength), Ink.fade(b, strength))

    /** `.meta-pill`: a dot or an icon, and a word. */
    private fun pill(box: RectF, word: String, back: IntArray, border: Int, ink: Int, dot: Int? = null, icon: CarIcons? = null, size: Float = 12f) {
        val round = box.height() / 2
        pen.fill(box, round, pen.gradient(box, back))
        pen.ring(box, round, 1f, border)
        pen.highlight(box, round)
        val y = box.centerY()
        val lead = if (dot != null) size * 0.95f else if (icon != null) size * 1.5f else 0f
        var x = box.centerX() - (lead + pen.width(word, kit.semi, size)) / 2
        if (dot != null) {
            pen.halo(x + 3.5f, y, 9f, Ink.fade(dot, 0.6f))
            pen.dot(x + 3.5f, y, 3.5f, dot)
        } else if (icon != null) {
            pen.icon(icon, x + size * 0.55f, y, size * 1.2f, ink)
        }
        x += lead
        pen.line(word, x, y, kit.semi, size, ink, box.right - x - 4)
    }

    // ---- a new chat ----

    /** The app's empty chat: the planet, the agent and its model, and things to ask for. */
    private fun hero(look: Look, body: RectF, view: JSONObject?) {
        val ready = view != null && !status(view).startsWith("Connecting")
        val asks = if (ready) SUGGESTIONS else emptyList()
        val x = body.centerX()
        val below = 34 + 30 + if (asks.isEmpty()) 0 else 56
        val size = minOf(body.height() - below - 12, body.width() * 0.8f, 240f)
        var y = body.top + maxOf(4f, (body.height() - size - below) / 2)
        if (size > 60) {
            pen.halo(x, y + size / 2, size * 0.7f, Ink.fade(look.second, 0.30f))
            pen.cover(look.planet, RectF(x - size / 2, y, x + size / 2, y + size))
            y += size
        }
        val name = pen.width(look.name, kit.display, 25f)
        pen.line(look.name, x - name / 2, y + 14, kit.display, 25f, Ink.WHITE) { pen.gradient(it, intArrayOf(look.first, look.second), degrees = 90.0) }
        y += 34
        val model = if (ready) view!!.optString("model").ifEmpty { "Ready" } else "Connecting…"
        val chip = pen.width(model, kit.semi, 13f) + 40
        pill(RectF(x - chip / 2, y, x + chip / 2, y + 26), model, tint(look.first, look.second, 0.2f), Ink.fade(look.second, 0.45f), Ink.TEXT, icon = CarIcons.BOLT, size = 13f)
        if (ready) target(RectF(x - chip / 2 - 8, y - 8, x + chip / 2 + 8, y + 34)) { taps.show(CarList.MODELS) }
        y += 30 + 12
        val wide = asks.map { pen.width(it.name, kit.semi, 14.5f) + 62 }
        var left = x - (wide.sum() + 10 * (asks.size - 1)) / 2
        for ((ask, w) in asks.zip(wide)) {
            // `.suggestion-card`: a round badge in its tone, and the words.
            val card = RectF(left, y, left + w, y + 42)
            pen.glow(card, 21f, 8f, 0x40000000, 3f)
            pen.fill(card, 21f, pen.gradient(card, intArrayOf(Ink.fade(look.ground[0], 0.85f), Ink.fade(look.ground[1], 0.85f))))
            pen.fill(card, 21f, pen.gradient(card, tint(ask.tone, ask.tone, 0.12f)))
            pen.ring(card, 21f, 1f, Ink.fade(ask.tone, 0.4f))
            pen.highlight(card, 21f)
            pen.dot(card.left + 21, card.centerY(), 15f, Ink.fade(ask.tone, 0.2f))
            pen.icon(ask.icon, card.left + 21, card.centerY(), 17f, ask.tone)
            pen.line(ask.name, card.left + 45, card.centerY(), kit.semi, 14.5f, Ink.TEXT)
            target(card) { taps.press(HandsFree.SAID, ask.prompt) }
            left += w + 10
        }
    }

    private class Suggestion(val name: String, val icon: CarIcons, val tone: Int, val prompt: String)

    // ---- messages ----

    private class Message(val mine: Boolean, val text: String)

    private fun messages(view: JSONObject?): List<Message> {
        if (view == null) return emptyList()
        val earlier = view.optJSONArray("earlier").objects().map { Message(it.optBoolean("mine"), it.optString("text")) }
        return (earlier + Message(true, view.optString("heard")) + Message(false, view.optString("reply")) + Message(true, view.optString("saying"))).filter { it.text.isNotBlank() }
    }

    /** Laid out messages; [draw] gets the top. */
    private class Block(val height: Float, val draw: (Float) -> Unit)

    /** As in the app's chat: from the top while they fit, else the newest at the bottom. */
    private fun thread(look: Look, messages: List<Message>, thinking: Boolean, body: RectF) {
        val left = 16f
        val right = body.right - 16
        val top = body.top + 14
        val most = (right - left) * 0.88f - 32
        val blocks = ArrayList<Block>()
        for ((at, message) in messages.withIndex()) {
            val last = at == messages.lastIndex
            if (message.mine) {
                val text = text(message.text, most, 3)
                blocks += Block(text.tall + 24) { y ->
                    val box = RectF(right - text.wide - 32, y, right, y + text.tall + 24)
                    pen.glow(box, 18f, 12f, 0x4d4632d2, 6f)
                    pen.bubble(box, pen.gradient(box, Ink.USER, floatArrayOf(0f, 0.55f, 1f), 135.0))
                    pen.draw(text, box.left + 16, box.top + 12)
                }
            } else {
                // The last reply leaves its question in sight: a glance, not a page.
                val asked = blocks.lastOrNull()?.height ?: 0f
                val lines = if (last) ((body.bottom - top - asked - GAP - 36 - 6) / LINE).toInt() else 3
                val text = text(message.text, right - left - 25, lines)
                blocks += Block(36 + text.tall) { y ->
                    author(look, left, y)
                    rail(look, left, y + 36, y + 36 + text.tall)
                    pen.draw(text, left + 25, y + 36)
                }
            }
        }
        if (thinking) {
            blocks += Block(36f + 30) { y ->
                author(look, left, y)
                rail(look, left, y + 36, y + 66)
                pill(RectF(left + 25, y + 36, left + 137, y + 66), "Thinking", tint(look.third, look.third, 0.14f), Ink.fade(look.third, 0.45f), look.ink, icon = CarIcons.SPARK, size = 13f)
            }
        }
        val all = blocks.sumOf { (it.height + GAP).toDouble() }.toFloat() - GAP
        var y = minOf(top, body.bottom - 6 - all)
        for (block in blocks) {
            if (y + block.height > body.top) block.draw(y)
            y += block.height + GAP
        }
    }

    private fun text(words: String, width: Float, lines: Int): StaticLayout = pen.text(words, kit.sans, 16.5f, Ink.TEXT, width, lines, 1.28f)

    private fun rail(look: Look, left: Float, top: Float, bottom: Float) = pen.fill(RectF(left + 13, top, left + 15, bottom), 1f, Ink.fade(look.second, 0.45f))

    /** `.msg-meta`: the agent's icon and name. */
    private fun author(look: Look, left: Float, top: Float) {
        val face = RectF(left, top, left + 28, top + 28)
        pen.glow(face, 14f, 7f, Ink.fade(look.second, 0.45f))
        pen.fill(face, 14f, pen.gradient(face, look.fill))
        pen.icon(look.icon, face.centerX(), face.centerY(), 16f, Ink.WHITE)
        pen.line(look.name, left + 36, face.centerY(), kit.display, 15f, look.ink)
    }

    // ---- the dock ----

    /** Why it can't go on, or that it listens, over the dock; returns the top of it. */
    private fun notice(look: Look, view: JSONObject?, bottom: Float): Float {
        val status = status(view)
        val listening = status.startsWith("Listening")
        if (!problem(status) && !listening) return bottom
        val ink = if (listening) look.ink else Ink.WARNING
        val wave = if (listening) WAVE.size * 6f + 8 else 0f
        val text = pen.text(status, kit.semi, 15f, ink, width - 60 - wave, 2, 1.15f)
        val wide = text.wide + wave + 36
        val box = RectF((width - wide) / 2, bottom - text.tall - 20, (width + wide) / 2, bottom)
        pen.fill(box, 18f, Ink.fade(look.ground[0], 0.92f))
        pen.fill(box, 18f, pen.gradient(box, tint(ink, ink, 0.14f)))
        pen.ring(box, 18f, 1f, Ink.fade(ink, 0.45f))
        if (listening) {
            for ((at, tall) in WAVE.withIndex()) {
                val x = box.left + 18 + at * 6
                val bar = RectF(x, box.centerY() - tall * 0.7f, x + 3.5f, box.centerY() + tall * 0.7f)
                pen.fill(bar, 1.75f, pen.gradient(bar, intArrayOf(look.first, look.second), degrees = 180.0))
            }
        }
        pen.draw(text, box.left + 18 + wave, box.top + 10)
        return box.top - 8
    }

    /** One glass bar of large buttons round the microphone. */
    private fun dock(look: Look, view: JSONObject?, open: CarList?): RectF {
        val box = RectF(10f, height - FOOT - DOCK, width - 10, height - FOOT)
        glass(look, box, 24f)
        val talking = view?.optBoolean("talking") == true
        val running = view?.optBoolean("running") == true
        val efforts = view?.optJSONArray("efforts").strings()
        val mic = DOCK - 12
        val gap = 6f
        val each = (box.width() - 16 - mic - 4 * gap - 8) / 4
        val slots = listOf(0, 1, 2, 3).map { at ->
            val x = box.left + 8 + at * (each + gap) + if (at > 1) mic + gap + 8 else 0f
            RectF(x, box.top + 8, x + each, box.bottom - 8)
        }
        key(look, slots[0], look.short, look.icon, look.first, open == CarList.PROVIDERS) { taps.show(if (open == CarList.PROVIDERS) null else CarList.PROVIDERS) }
        key(look, slots[1], view?.optString("model").orEmpty().ifEmpty { "Model" }, CarIcons.BOLT, look.ink, open == CarList.MODELS) { taps.show(if (open == CarList.MODELS) null else CarList.MODELS) }
        val effort = view?.optString("effort").orEmpty()
        key(look, slots[2], effort.ifEmpty { "No effort" }, null, Ink.WARNING, open == CarList.EFFORTS, on = efforts.isNotEmpty()) { taps.show(if (open == CarList.EFFORTS) null else CarList.EFFORTS) }
        bars(slots[2].centerX(), slots[2].top + 22, efforts, effort)
        if (running) key(look, slots[3], "Stop", CarIcons.STOP, Ink.DANGER, false) { taps.press(HandsFree.STOP) }
        else key(look, slots[3], "Sessions", CarIcons.MENU, look.ink, false) { taps.show(CarList.SESSIONS) }
        // `AI_CHAT_DISCLAIMER_SHORT`, as under the app's composer.
        val note = pen.width(DISCLAIMER, kit.sans, 11.5f)
        pen.line(DISCLAIMER, maxOf(8f, (width - note) / 2), height - 11, kit.sans, 11.5f, Ink.MUTED, width - 16)
        // The microphone, a little out of the bar.
        val round = RectF(box.centerX() - mic / 2, box.centerY() - mic / 2 - 4, box.centerX() + mic / 2, box.centerY() + mic / 2 - 4)
        val half = mic / 2
        val color = if (talking) Ink.DANGER else look.second
        pen.glow(round, half, 12f, Ink.fade(color, 0.6f), 2f)
        pen.fill(round, half, Ink.fade(look.ground[0], 1f))
        pen.ring(round, half, 2f, shader = pen.gradient(round, if (talking) intArrayOf(Ink.DANGER, Ink.WARNING) else intArrayOf(look.first, Ink.WHITE, look.third)))
        val face = RectF(round).apply { inset(4f, 4f) }
        if (talking) pen.fill(face, half, Ink.fade(Ink.DANGER, 0.28f)) else pen.fill(face, half, pen.gradient(face, look.fill))
        pen.highlight(face, half, 0.35f)
        pen.icon(if (talking) CarIcons.CLOSE else CarIcons.MIC, face.centerX(), face.centerY(), 32f, Ink.WHITE)
        target(RectF(round).apply { inset(-6f, -10f) }) { if (talking) taps.press(HandsFree.PAUSE) else taps.talk() }
        return RectF(box.left, round.top, box.right, box.bottom)
    }

    /** A button of the dock: its icon over its word. */
    private fun key(look: Look, box: RectF, word: String, icon: CarIcons?, tone: Int, open: Boolean, on: Boolean = true, run: () -> Unit) {
        val shade = if (on) 1f else 0.4f
        pen.fill(box, 16f, pen.gradient(box, if (open) tint(look.first, look.second, 0.42f) else intArrayOf(Ink.RAISED, Ink.fade(look.second, 0.12f))))
        pen.ring(box, 16f, 1f, if (open) Ink.fade(look.second, 0.7f) else Ink.BORDER)
        pen.highlight(box, 16f)
        if (icon != null) pen.icon(icon, box.centerX(), box.top + 22, 23f, Ink.fade(tone, shade))
        // "Gemini Neon" is still told by its last word.
        val room = box.width() - 10
        val short = if (pen.width(word, kit.semi, 13f) > room) word.substringAfter(' ') else word
        val wide = minOf(pen.width(short, kit.semi, 13f), room)
        pen.line(short, box.centerX() - wide / 2, box.bottom - 15, kit.semi, 13f, Ink.fade(Ink.TEXT, shade), wide + 0.5f)
        if (on) target(RectF(box).apply { inset(-3f, -6f) }, run)
    }

    /** `.effort-bars` round [x] and [y]. */
    private fun bars(x: Float, y: Float, efforts: List<String>, effort: String) {
        val count = efforts.size.coerceIn(1, 6)
        val at = efforts.indexOf(effort)
        for (bar in 0 until count) {
            val tall = 7f + bar * (13f / count)
            val left = x - count * 3.5f + bar * 7
            val shape = RectF(left, y + 9 - tall, left + 4.5f, y + 9)
            val lit = bar <= at
            if (lit) pen.glow(shape, 1.5f, 4f, Ink.fade(Ink.WARNING, 0.6f))
            pen.fill(shape, 1.5f, if (lit) Ink.WARNING else 0x4796a5ff)
        }
    }

    /** The composer's glass: the app's own, with the flowing edge and its glint round it. */
    private fun glass(look: Look, box: RectF, round: Float) {
        pen.glow(box, round, 13f, 0x59000000, -2f)
        pen.glow(box, round, 11f, Ink.fade(look.second, 0.25f))
        pen.glass(look.panel, box, round)
        pen.highlight(box, round, 0.10f)
        pen.ring(box, round, 1.6f, shader = pen.gradient(box, intArrayOf(look.first, look.second, Ink.WHITE, look.third, look.second, look.first), floatArrayOf(0f, 0.36f, 0.5f, 0.58f, 0.8f, 1f), 100.0))
    }

    // ---- menus ----

    /** A glass panel over the dock with a heading; returns it. */
    private fun panel(look: Look, title: String, tall: Float, bottom: Float): RectF {
        val box = RectF(10f, bottom - tall, width - 10, bottom)
        glass(look, box, 20f)
        target(box) {}
        pen.line(title, box.left + 18, box.top + 24, kit.display, 17f, Ink.TEXT)
        return box
    }

    /** Each agent with its planet. A tap starts a chat with it. */
    private fun providers(look: Look, view: JSONObject?, bottom: Float) {
        val here = view?.optJSONArray("agents").strings()
        val agents = Look.all.filter { it.id in here }
        val rows = (agents.size + 1) / 2
        val each = minOf(84f, (bottom - 8 - 50) / rows - 8)
        val box = panel(look, "New session with", 44 + rows * (each + 8) + 6, bottom)
        val half = (box.width() - 24 - 8) / 2
        for ((at, agent) in agents.withIndex()) {
            val x = box.left + 12 + (at % 2) * (half + 8)
            val y = box.top + 44 + (at / 2) * (each + 8)
            val tile = RectF(x, y, x + half, y + each)
            val chosen = agent.id == look.id
            pen.glass(agent.panel, tile, 16f)
            pen.fill(tile, 16f, pen.gradient(tile, tint(agent.first, agent.second, if (chosen) 0.28f else 0.08f)))
            pen.ring(tile, 16f, if (chosen) 2f else 1f, Ink.fade(agent.second, if (chosen) 0.9f else 0.4f))
            pen.highlight(tile, 16f)
            val planet = each + 6
            pen.cover(agent.planet, RectF(tile.left + 2, tile.centerY() - planet / 2, tile.left + 2 + planet, tile.centerY() + planet / 2))
            pen.line(agent.name, tile.left + planet + 6, tile.centerY(), kit.display, 17f, agent.ink, tile.width() - planet - 14)
            target(RectF(tile).apply { inset(-4f, -4f) }) {
                taps.press(HandsFree.NEW, agent.id)
                taps.show(null)
            }
        }
    }

    private fun models(look: Look, view: JSONObject, page: Int, bottom: Float) {
        val models = view.optJSONArray("models").objects()
        val fits = maxOf(1, ((bottom - 8 - 44 - 8) / OPTION).toInt())
        val pages = maxOf(1, (models.size + fits - 1) / fits)
        val start = models.indexOfFirst { it.optBoolean("chosen") }.coerceAtLeast(0) / fits
        val rows = models.drop(Math.floorMod(start + page, pages) * fits).take(fits)
        val box = panel(look, "Model", 44 + (if (pages > 1) fits else rows.size) * OPTION + 8, bottom)
        if (pages > 1) {
            val more = RectF(box.right - 12 - 92, box.top + 6, box.right - 12, box.top + 40)
            pill(more, "More", intArrayOf(Ink.RAISED, Ink.fade(look.second, 0.12f)), Ink.BORDER, Ink.TEXT, icon = CarIcons.DOWN, size = 14f)
            target(RectF(more).apply { inset(-10f, -6f) }) { taps.older(page + 1) }
        }
        var y = box.top + 44
        for (model in rows) {
            val row = RectF(box.left + 8, y, box.right - 8, y + OPTION - 4)
            val chosen = model.optBoolean("chosen")
            pen.fill(row, 14f, pen.gradient(row, if (chosen) tint(look.first, look.second, 0.34f) else intArrayOf(Ink.SURFACE, Ink.SURFACE), degrees = 90.0))
            if (chosen) {
                pen.ring(row, 14f, 1f, Ink.fade(look.second, 0.5f))
                pen.icon(CarIcons.CHECK, row.right - 22, row.centerY(), 22f, look.ink)
            }
            val name = pen.line(model.optString("name"), row.left + 16, row.centerY(), kit.semi, 17f, if (chosen) look.ink else Ink.TEXT, row.width() - 60)
            pen.line(model.optString("detail"), row.left + name + 28, row.centerY(), kit.sans, 13f, Ink.MUTED, row.width() - name - 76)
            target(row) {
                taps.press(HandsFree.MODEL, model.optString("id"))
                taps.show(null)
            }
            y += OPTION
        }
    }

    private fun efforts(look: Look, view: JSONObject, bottom: Float) {
        val efforts = view.optJSONArray("efforts").strings()
        val effort = view.optString("effort")
        val box = panel(look, "Effort", 44f + 78 + 12, bottom)
        val each = (box.width() - 24 + 6) / maxOf(efforts.size, 1)
        for ((at, name) in efforts.withIndex()) {
            val tile = RectF(box.left + 12 + at * each, box.top + 44, box.left + 12 + (at + 1) * each - 6, box.top + 44 + 78)
            val chosen = name == effort
            if (chosen) {
                pen.glow(tile, 16f, 8f, Ink.fade(look.second, 0.45f))
                pen.fill(tile, 16f, pen.gradient(tile, look.fill))
            } else {
                pen.fill(tile, 16f, Ink.RAISED)
                pen.ring(tile, 16f, 1f, Ink.BORDER)
            }
            pen.highlight(tile, 16f, if (chosen) 0.3f else 0.14f)
            bars(tile.centerX(), tile.top + 26, efforts, name)
            val wide = pen.width(name, kit.semi, 15f)
            pen.line(name, tile.centerX() - wide / 2, tile.bottom - 18, kit.semi, 15f, if (chosen) Ink.WHITE else Ink.SECONDARY)
            target(RectF(tile).apply { inset(-3f, -6f) }) {
                taps.press(HandsFree.EFFORT, name)
                taps.show(null)
            }
        }
    }

    // ---- approvals and questions ----

    /** The approval card above the composer; returns the top of it. */
    private fun approval(look: Look, ask: JSONObject, bottom: Float): Float {
        val options = ask.optJSONArray("options").strings()
        val question = ask.optBoolean("question")
        val inner = width - 20 - 28
        val text = pen.text(ask.optString("text").ifEmpty { "The agent needs an answer" }, kit.semi, 16f, Ink.TEXT, inner, 4)
        // Buttons in rows, as wide as their words.
        val buttons = when {
            // What it would do can't be judged here: allowing it is for the phone.
            !question -> listOf("Deny" to { taps.press(HandsFree.DENY) })
            else -> options.take(6).map { it to { taps.press(HandsFree.ANSWER, it) } } + ("Skip" to { taps.press(HandsFree.DENY) })
        }
        val rows = ArrayList<ArrayList<Triple<RectF, String, () -> Unit>>>()
        var x = 0f
        for ((name, run) in buttons) {
            val wide = minOf(pen.width(name, kit.semi, 14f) + 36, inner)
            if (rows.isEmpty() || x + wide > inner) {
                rows.add(ArrayList())
                x = 0f
            }
            rows.last().add(Triple(RectF(x, 0f, x + wide, BUTTON), name, run))
            x += wide + 8
        }
        val tall = 14 + 26 + 8 + text.tall + 12 + rows.size * (BUTTON + 8) + 6
        val box = RectF(10f, bottom - tall, width - 10, bottom)
        pen.glow(box, 18f, 14f, 0x66000000, 4f)
        glass(look, box, 18f)
        val left = box.left + 14
        val badge = RectF(left, box.top + 14, left + 26, box.top + 40)
        pen.fill(badge, 8f, Ink.fade(Ink.WARNING, 0.16f))
        pen.icon(CarIcons.SHIELD, badge.centerX(), badge.centerY(), 16f, Ink.WARNING)
        pen.line(if (question) "QUESTION" else "APPROVE ON THE PHONE", badge.right + 8, badge.centerY(), kit.display, 13f, Ink.WARNING)
        pen.draw(text, left, badge.bottom + 8)
        var y = badge.bottom + 8 + text.tall + 12
        for (row in rows) {
            for (item in row) {
                val (place, name, run) = item
                val button = RectF(place).apply { offset(left, y) }
                val deny = name == if (question) "Skip" else "Deny"
                pen.fill(button, 10f, if (deny) Ink.fade(Ink.DANGER, 0.15f) else Ink.RAISED)
                pen.ring(button, 10f, 1f, if (deny) Ink.fade(Ink.DANGER, 0.45f) else Ink.BORDER)
                val wide = minOf(pen.width(name, kit.semi, 14f), button.width() - 20)
                pen.line(name, button.centerX() - wide / 2, button.centerY(), kit.semi, 14f, if (deny) Ink.DANGER else Ink.TEXT, wide + 1)
                target(RectF(button).apply { inset(-4f, -4f) }, run)
            }
            y += BUTTON + 8
        }
        return box.top - 8
    }

    // ---- sidebar ----

    private fun sidebar(look: Look, view: JSONObject?, page: Int) {
        val box = RectF(0f, 0f, minOf(width - 40, 350f), height)
        pen.glow(box, 0f, 20f, 0x99000000.toInt())
        pen.glass(look.side, box, 0f)
        val edge = RectF(box.right - 2f, 0f, box.right, height)
        pen.fill(edge, 0f, pen.gradient(edge, intArrayOf(look.first, look.third, Ink.WHITE, look.third, look.second), floatArrayOf(0f, 0.35f, 0.5f, 0.65f, 1f), 180.0))
        // Taps beside the rows do nothing.
        target(box) {}
        val left = 16f
        val right = box.right - 16
        val half = (right - left - 8) / 2
        val head = HEADER / 2
        pen.line("Sessions", left, head, kit.display, 23f, Ink.WHITE) { pen.gradient(it, intArrayOf(look.first, look.second), degrees = 90.0) }
        pen.icon(CarIcons.CLOSE, right - 12, head, 24f, Ink.TEXT)
        target(RectF(right - 50, 0f, box.right, HEADER)) { taps.show(null) }
        val chats = view?.optJSONArray("chats").objects()
        var y = HEADER - 4
        val fits = maxOf(1, ((height - 8 - y) / ROW).toInt())
        val paged = chats.size > fits
        val each = if (paged) maxOf(1, ((height - 56 - y) / ROW).toInt()) else fits
        val pages = maxOf(1, (chats.size + each - 1) / each)
        val shown = page.coerceIn(0, pages - 1)
        if (chats.isEmpty()) pen.line("No chats yet", left, y + 20, kit.sans, 14f, Ink.MUTED)
        for (chat in chats.drop(shown * each).take(each)) {
            row(look, chat, RectF(left - 6, y, right + 6, y + ROW - 4))
            y += ROW
        }
        if (paged) {
            val foot = height - 50
            pen.fill(RectF(0f, foot - 4, box.right - 1.5f, foot - 3), 0f, Ink.BORDER)
            val newer = RectF(left, foot + 2, left + half, foot + 42)
            val older = RectF(left + half + 8, foot + 2, right, foot + 42)
            for ((button, name, icon, to) in listOf(Step(newer, "Newer", CarIcons.UP, shown - 1), Step(older, "Older", CarIcons.DOWN, shown + 1))) {
                val can = to in 0 until pages
                pill(button, name, intArrayOf(Ink.RAISED, Ink.SURFACE), Ink.BORDER, if (can) Ink.TEXT else Ink.fade(Ink.MUTED, 0.5f), icon = icon, size = 13f)
                target(button) { if (can) taps.older(to) }
            }
        }
    }

    private data class Step(val box: RectF, val name: String, val icon: CarIcons, val to: Int)

    /** `row_content` of the drawer: avatar, title and agent, place and time. */
    private fun row(look: Look, chat: JSONObject, box: RectF) {
        val agent = Look.of(chat.optString("agent"))
        val title = chat.optString("title")
        if (chat.optBoolean("open")) {
            pen.fill(box, 14f, pen.gradient(box, tint(look.first, look.second)))
            pen.ring(box, 14f, 1f, Ink.fade(look.second, 0.45f))
        }
        val y = box.centerY()
        val face = RectF(box.left + 10, y - 21, box.left + 52, y + 21)
        val hue = chat.optString("id").fold(0) { h, c -> (h * 31 + c.code) % 360 }.toFloat()
        pen.fill(face, 11f, pen.gradient(face, intArrayOf(hsl(hue, 0.70f, 0.48f), hsl(hue + 40, 0.65f, 0.38f)), degrees = 135.0))
        pen.highlight(face, 11f, 0.35f)
        val initials = title.split(Regex("[^A-Za-z0-9]+")).filter { it.isNotEmpty() }.take(2).joinToString("") { it.take(1).uppercase() }.ifEmpty { "?" }
        pen.line(initials, face.centerX() - pen.width(initials, kit.display, 15f) / 2, y, kit.display, 15f, Ink.WHITE)
        val left = face.right + 12
        val right = box.right - 10
        val upper = y - 11
        val lower = y + 12
        val tag = pen.width(agent.short, kit.semi, 11f) + 16
        val badge = RectF(right - tag, upper - 9, right, upper + 9)
        pen.fill(badge, 9f, pen.gradient(badge, tint(agent.first, agent.second)))
        pen.line(agent.short, badge.left + 8, upper, kit.semi, 11f, agent.ink)
        pen.line(title, left, upper, kit.sans, 16f, Ink.TEXT, badge.left - 8 - left)
        val state = chat.optString("state")
        val busy = state == "working" || state == "needs you"
        val wide = pen.width(state, kit.sans, 13f)
        pen.line(state, right - wide, lower, kit.sans, 13f, if (busy) Ink.WARNING else Ink.MUTED)
        val place = chat.optString("place")
        if (place.isNotEmpty()) {
            pen.icon(CarIcons.FOLDER, left + 5.5f, lower, 11f, Ink.MUTED)
            pen.line(place, left + 15, lower, kit.mono, 12.5f, Ink.MUTED, right - wide - 8 - left - 15)
        }
        target(box) {
            taps.press(HandsFree.OPEN, chat.optString("id"))
            taps.show(null)
        }
    }

    private fun hsl(hue: Float, saturation: Float, light: Float) = androidx.core.graphics.ColorUtils.HSLToColor(floatArrayOf(hue % 360, saturation, light))

    private companion object {
        /** The top of the sidebar, and the line under the dock. */
        const val HEADER = 72f
        const val FOOT = 22f
        const val DISCLAIMER = "AI can make mistakes and have conflicts of interest. Verify its work."
        const val BUTTON = 44f
        const val ROW = 68f
        const val OPTION = 52f
        const val DOCK = 82f
        /** Between messages, and the height of a line of one. */
        const val GAP = 16f
        const val LINE = 25.8f
        val WAVE = floatArrayOf(4f, 9f, 6f, 14f, 10f, 16f, 8f, 12f, 5f)

        /** Like the app's (`empty_chat` in `android-egui/src/lib.rs`), but for reading and the web only. */
        val SUGGESTIONS = listOf(
            Suggestion("Explain this project", CarIcons.FOLDER, 0xff5ad08a.toInt(), "Explain what this project does and how it is built up, in a few sentences to be read aloud."),
            Suggestion("What's new?", CarIcons.SEARCH, 0xffa78bfa.toInt(), "Look up on the web what is new with the main tools and libraries this project uses, and tell me the few things that matter to it, briefly."),
        )
    }
}
