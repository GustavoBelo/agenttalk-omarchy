pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    property string state: "starting"
    property string approvalUrl: ""
    property string errorText: ""
    property bool closing: false
    property bool drawerOpen: false
    property string activeEngine: ""
    property string enginePreference: "auto"
    property var creditRemaining: null
    property var creditCap: null
    property string creditStatus: ""
    property string fallbackReason: ""
    property string sttLocation: "auto"
    property string sttWorker: ""
    property var sttLatencyMs: null
    readonly property string engineLabel: activeEngine === "gemini-live" ? "Gemini"
        : activeEngine === "gpt-live-subscription" ? "GPT-Live"
        : activeEngine === "local-cascade" ? "Local" : "Voice"
    readonly property string engineColor: activeEngine === "gemini-live" ? (creditRemaining !== null && creditRemaining < 1.5 ? "#e8a94f" : "#5edac5")
        : activeEngine === "gpt-live-subscription" ? "#9b91f4" : "#91a4b8"
    readonly property string microText: activeEngine === "gemini-live" ? "Gemini" + (creditRemaining !== null ? " · $" + Number(creditRemaining).toFixed(2) : "")
        : activeEngine === "local-cascade" ? "Local" + (sttWorker ? " · " + sttWorker : "") : engineLabel

    function sendControl(action: string, value: string): void {
        if (engine.running)
            engine.write(JSON.stringify({type: "cmd", action: action, value: value}) + "\n");
    }


    readonly property string badgeText: Quickshell.env("AGENTTALK_BADGE") || "A"
    readonly property bool usePortuguese: {
        const lang = (Quickshell.env("AGENTTALK_LANG") || Quickshell.env("LANG") || "").toLowerCase();
        return lang.startsWith("pt");
    }
    readonly property string statusText: {
        if (usePortuguese) {
            switch (state) {
                case "listening": return "Ouvindo"
                case "processing": return "Processando"
                case "speaking": return "Falando"
                case "authorize": return "Autorizar"
                case "error": return "Sessão fechada"
                case "closing": return "Encerrando"
                default: return "Iniciando"
            }
        }
        switch (state) {
            case "listening": return "Listening"
            case "processing": return "Processing"
            case "speaking": return "Speaking"
            case "authorize": return "Authorize"
            case "error": return "Session closed"
            case "closing": return "Closing"
            default: return "Starting"
        }
    }

    function normalizeState(raw: string): string {
        switch (raw) {
            case "thinking": return "processing"
            case "replying": return "speaking"
            default: return raw
        }
    }

    function closeOverlay(): void {
        if (closing)
            return;
        closing = true;
        state = "closing";
        if (engine.running)
            engine.signal(15);
        else
            Qt.quit();
    }

    IpcHandler {
        id: ipc
        target: "agenttalk"
        function toggle(): void { root.closeOverlay(); }
        function close(): void { root.closeOverlay(); }
        function status(): string {
            return JSON.stringify({
                running: true,
                state: root.state,
                label: root.statusText,
                message: root.errorText,
                closing: root.closing,
                engine: root.activeEngine,
                geminiCreditRemainingUsd: root.creditRemaining,
                geminiCreditCapUsd: root.creditCap,
                sttLocation: root.sttLocation,
                sttWorker: root.sttWorker
            });
        }
        function setSttLocation(loc: string): void {
            if (["auto", "this-device", "omarchy", "mac"].includes(loc))
                root.sendControl("set_stt_location", loc);
        }
        function setEngine(eng: string): void {
            if (["auto", "gemini-live", "gpt-live-subscription", "local-cascade"].includes(eng)) {
                root.enginePreference = eng;
                root.sendControl("set_engine", eng);
            }
        }
        function setState(newState: string, message: string): void {
            if (root.closing)
                return;
            root.state = root.normalizeState(newState);
            root.errorText = message || "";
        }
    }

    Process {
        id: engine
        stdinEnabled: true
        command: [Quickshell.env("AGENTTALK_OVERLAY_BIN") || (Quickshell.shellDir + "/../bin/agenttalk-overlay"), "--run"]
        running: Quickshell.env("AGENTTALK_OVERLAY_PREVIEW") !== "1"
        stdout: SplitParser {
            onRead: line => {
                if (root.closing)
                    return;
                try {
                    const event = JSON.parse(line);
                    if (event.type === "meta") {
                        root.activeEngine = event.engine || "";
                        root.creditRemaining = event.gemini_credit_remaining_usd ?? null;
                        root.creditCap = event.gemini_credit_cap_usd ?? null;
                        root.creditStatus = event.gemini_credit_status || "";
                        root.fallbackReason = event.fallback_reason || "";
                        root.sttLocation = event.stt_location || "auto";
                        root.sttWorker = event.stt_worker || "";
                        root.sttLatencyMs = event.stt_latency_ms ?? null;
                        return;
                    }
                    if (!event.state)
                        return;
                    const next = root.normalizeState(event.state);
                    root.state = next;
                    root.approvalUrl = event.url || "";
                    root.errorText = event.message || "";
                    if (next === "closing")
                        Qt.quit();
                } catch (err) {
                    console.warn("AgentTalk: invalid state event");
                }
            }
        }
        onExited: {
            if (root.closing || root.state === "closing") {
                Qt.quit();
            } else if (root.state !== "error") {
                root.state = "error";
                root.errorText = root.usePortuguese
                    ? "Abra o AgentTalk novamente pelo atalho."
                    : "Open AgentTalk again using the shortcut.";
            }
        }
    }

    PanelWindow {
        anchors { top: true; right: true }
        margins { top: 44; right: 22 }
        screen: Quickshell.screens.find(s => s.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "agenttalk-overlay"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        color: "transparent"
        implicitWidth: root.drawerOpen ? 296 : (root.errorText ? 216 : 124)
        implicitHeight: content.implicitHeight
        mask: Region {
            Region { item: microPill }
            Region { item: root.approvalUrl ? authorize : null }
            Region { item: root.drawerOpen ? drawer : null }
        }

        Column {
            id: content
            width: parent.width
            spacing: 4

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 44
                height: 44
                radius: 22
                color: root.state === "listening" ? "#0c604a"
                    : root.state === "speaking" ? "#0f5278"
                    : root.state === "error" ? "#8f374a"
                    : root.state === "processing" ? "#503ccc"
                    : "#3a3466"
                border.width: 2
                border.color: root.state === "listening" ? "#66e4b8"
                    : root.state === "speaking" ? "#7ad7ff"
                    : root.state === "error" ? "#ff9ba9"
                    : root.state === "processing" ? "#bdb5ff"
                    : "#a9a2d6"

                Text {
                    anchors.centerIn: parent
                    text: root.badgeText
                    color: "#ffffff"
                    font.pixelSize: 20
                    font.weight: Font.DemiBold
                }
            }

            Rectangle {
                id: authorize
                anchors.horizontalCenter: parent.horizontalCenter
                width: label.implicitWidth + 16
                height: 24
                radius: 12
                color: root.approvalUrl ? "#503ccc" : "#ec171727"

                Text {
                    id: label
                    anchors.centerIn: parent
                    text: root.statusText
                    color: "#f5f3ff"
                    font.pixelSize: 13
                    font.weight: Font.Medium
                }

                MouseArea {
                    anchors.fill: parent
                    enabled: root.approvalUrl.length > 0
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        const url = root.approvalUrl;
                        root.approvalUrl = "";
                        root.state = "starting";
                        Qt.openUrlExternally(url);
                    }
                }
            }

            Rectangle {
                id: microPill
                anchors.horizontalCenter: parent.horizontalCenter
                width: microLabel.implicitWidth + 18
                height: 20
                radius: 10
                color: "#ec171727"
                border.width: 1
                border.color: root.engineColor
                Text { id: microLabel; anchors.centerIn: parent; text: root.microText; color: "#f5f3ff"; font.pixelSize: 10 }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: root.drawerOpen = !root.drawerOpen }
            }

            Rectangle {
                id: drawer
                anchors.horizontalCenter: parent.horizontalCenter
                width: 296
                height: drawerContents.implicitHeight + 20
                visible: root.drawerOpen
                radius: 10
                color: "#f21b1b2b"
                border.color: "#566076"
                Column {
                    id: drawerContents
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                    spacing: 7
                    Text {
                        width: parent.width
                        color: "white"
                        font.pixelSize: 12
                        text: root.engineLabel + (root.creditRemaining !== null && root.creditCap !== null ? " · US$ " + Number(root.creditRemaining).toFixed(2) + " / " + Number(root.creditCap).toFixed(2) : "")
                    }
                    Rectangle {
                        width: parent.width; height: 4; radius: 2; color: "#424759"
                        Rectangle { height: parent.height; radius: 2; width: root.creditCap > 0 && root.creditRemaining !== null ? parent.width * Math.max(0, Math.min(1, root.creditRemaining / root.creditCap)) : 0; color: root.creditRemaining < 1.5 ? "#e8a94f" : "#5edac5" }
                    }
                    Text {
                        width: parent.width
                        visible: root.fallbackReason === "gemini_credit_cap_reached"
                            || root.fallbackReason === "vertex_trial_expired"
                            || root.fallbackReason === "vertex_credit_cap_reached"
                        text: root.usePortuguese
                            ? (root.fallbackReason === "vertex_trial_expired"
                                ? "Período de teste Vertex encerrado; motor alternativo ativo."
                                : "Crédito Gemini/Vertex esgotado; motor alternativo ativo.")
                            : (root.fallbackReason === "vertex_trial_expired"
                                ? "Vertex trial expired; fallback active."
                                : "Gemini/Vertex credit exhausted; fallback active.")
                        color: "#e8a94f"; font.pixelSize: 10; wrapMode: Text.WordWrap
                    }
                    Row {
                        spacing: 4
                        Repeater {
                            model: [{label:"Auto", value:"auto"}, {label:"Gemini", value:"gemini-live"}, {label:"GPT-Live", value:"gpt-live-subscription"}, {label:"Local", value:"local-cascade"}]
                            Rectangle {
                                required property var modelData
                                width: engineButton.implicitWidth + 14; height: 24; radius: 12
                                color: root.enginePreference === modelData.value ? "#514b89" : "#35384a"
                                Text { id: engineButton; anchors.centerIn: parent; text: parent.modelData.label; color: "white"; font.pixelSize: 10 }
                                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: ipc.setEngine(parent.modelData.value) }
                            }
                        }
                    }
                    Text { color: "#d7dceb"; font.pixelSize: 11; text: "STT" + (root.sttWorker ? " · " + root.sttWorker : "") + (root.sttLatencyMs !== null ? " (" + (root.sttLatencyMs / 1000).toFixed(1) + "s)" : "") }
                    Row {
                        spacing: 4
                        Repeater {
                            model: [{label:"Auto", value:"auto"}, {label:"Local", value:"this-device"}, {label:"Omarchy", value:"omarchy"}, {label:"Mac", value:"mac"}]
                            Rectangle {
                                required property var modelData
                                width: sttButton.implicitWidth + 14; height: 24; radius: 12
                                color: root.sttLocation === modelData.value ? "#514b89" : "#35384a"
                                Text { id: sttButton; anchors.centerIn: parent; text: parent.modelData.label; color: "white"; font.pixelSize: 10 }
                                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: ipc.setSttLocation(parent.modelData.value) }
                            }
                        }
                    }
                }
            }

            Text {
                visible: root.errorText.length > 0
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: root.errorText
                color: "#f5f3ff"
                style: Text.Outline
                styleColor: "#222233"
                font.pixelSize: 11
            }
        }
    }
}
