import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "io.github.nimbly8836.kaptu"

  property bool popupOpen: false
  property bool kaptuInstalled: true
  property bool autoCheck: true
  property bool copiedUrl: false
  property bool recordingActive: false
  property bool recordingPaused: false
  property int recordingElapsedMs: 0

  readonly property string stateHome: Quickshell.env("XDG_STATE_HOME") || (Quickshell.env("HOME") + "/.local/state")
  readonly property string recordingStatePath: stateHome + "/kaptu/recording.json"

  readonly property string releaseTag: "v0.2.1"
  readonly property string releaseUrl: "https://github.com/Nimbly8836/kaptu/releases/tag/v0.2.1"

  readonly property var allowedActions: [
    "capture",
    "scroll",
    "record",
    "stop",
    "ocr",
    "history",
    "pin",
    "settings"
  ]

  function formatElapsed(ms) {
    var totalSec = Math.max(0, Math.floor(ms / 1000))
    var mins = Math.floor(totalSec / 60)
    var secs = totalSec % 60
    return (mins < 10 ? "0" : "") + String(mins) + ":" + (secs < 10 ? "0" : "") + String(secs)
  }

  function clearRecordingState() {
    root.recordingActive = false
    root.recordingPaused = false
    root.recordingElapsedMs = 0
  }

  function parseRecordingState(raw) {
    var text = String(raw || "").trim()
    if (!text || text.length > 4096) {
      root.clearRecordingState()
      return
    }
    try {
      var obj = JSON.parse(text)
      if (!obj || typeof obj !== "object" || !obj.recording) {
        root.clearRecordingState()
        return
      }
      var ms = Number(obj.elapsed_ms)
      if (!isFinite(ms) || ms < 0) ms = 0
      if (ms > 86400000) ms = 86400000
      root.recordingActive = true
      root.recordingPaused = Boolean(obj.paused)
      root.recordingElapsedMs = Math.floor(ms)
    } catch (e) {
      root.clearRecordingState()
    }
  }

  function close() {
    popupOpen = false
  }

  function checkInstalled() {
    if (!checkProc.running) {
      checkProc.running = true
    }
  }

  function runKaptu(subcommand) {
    if (!root.kaptuInstalled) {
      root.popupOpen = true
      return
    }
    if (root.allowedActions.indexOf(subcommand) === -1) {
      return
    }
    root.popupOpen = false
    if (root.bar) {
      root.bar.run("kaptu " + subcommand)
    }
  }

  function copyReleaseUrl() {
    if (!copyProc.running) {
      copyProc.running = true
    }
    root.copiedUrl = true
  }

  function openReleasePage() {
    root.popupOpen = false
    if (!openReleaseProc.running) {
      openReleaseProc.running = true
    }
  }

  Component.onCompleted: {
    if (root.autoCheck) {
      root.checkInstalled()
    }
  }

  onPopupOpenChanged: {
    if (popupOpen) {
      root.copiedUrl = false
      if (root.autoCheck) {
        root.checkInstalled()
      }
    }
  }

  Process {
    id: checkProc
    command: ["/bin/sh", "-c", "command -v kaptu >/dev/null 2>&1"]
    onExited: function(code) {
      root.kaptuInstalled = (code === 0)
    }
  }

  Process {
    id: copyProc
    command: ["wl-copy", "--", root.releaseUrl]
  }

  Process {
    id: openReleaseProc
    command: ["xdg-open", root.releaseUrl]
  }

  // Zero-polling inotify watcher for Kaptu's persistent recording state file (`~/.local/state/kaptu/recording.json`).
  FileView {
    id: recordingStateFile
    path: root.autoCheck ? root.recordingStatePath : ""
    watchChanges: root.autoCheck
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.parseRecordingState(text())
    onLoadFailed: {
      if (root.autoCheck) root.clearRecordingState()
    }
  }

  // Active-only timer: never runs while idle; keeps the bar timer ticking smoothly during recording.
  Timer {
    running: root.recordingActive && !root.recordingPaused
    interval: 1000
    repeat: true
    onTriggered: root.recordingElapsedMs += 1000
  }

  Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  implicitWidth: root.vertical ? (root.barSize || button.implicitWidth) : button.implicitWidth
  implicitHeight: root.vertical ? button.implicitHeight : (root.barSize || button.implicitHeight)

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.recordingActive
      ? (root.vertical ? "󰑊" : ("󰑊 " + root.formatElapsed(root.recordingElapsedMs)))
      : "󰄀"
    active: root.popupOpen || root.recordingActive
    dimmed: !root.kaptuInstalled && !root.recordingActive
    tooltipText: root.recordingActive
      ? strings.t("tooltip.recording").arg(root.formatElapsed(root.recordingElapsedMs))
      : (root.kaptuInstalled ? strings.t("tooltip") : strings.t("tooltip.missing"))
    onPressed: function(mouseButton) {
      if (!root.kaptuInstalled) {
        root.popupOpen = !root.popupOpen
        return
      }
      if (mouseButton === Qt.RightButton) {
        root.popupOpen = !root.popupOpen
      } else if (mouseButton === Qt.MiddleButton) {
        root.runKaptu("history")
      } else if (root.recordingActive) {
        root.runKaptu("stop")
      } else {
        root.runKaptu("capture")
      }
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(
      root.kaptuInstalled
        ? Math.max(Style.space(220), menuContentWidth + Style.spacing.popupPadding * 2)
        : Style.space(320)
    )
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    readonly property real menuContentWidth: Math.max(
      rowStop.visible ? rowStop.contentWidth : 0,
      rowCapture.contentWidth,
      rowScroll.contentWidth,
      rowRecord.contentWidth,
      rowOcr.contentWidth,
      rowHistory.contentWidth,
      rowPin.contentWidth,
      rowSettings.contentWidth
    )

    Column {
      id: column
      width: parent.width
      spacing: Style.space(4)

      Item {
        width: parent.width
        height: titleText.implicitHeight + Style.space(6)

        Text {
          id: titleText
          anchors.left: parent.left
          anchors.leftMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          textFormat: Text.PlainText
          text: strings.t("title")
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.subtitle
          font.bold: true
        }

        Text {
          anchors.right: parent.right
          anchors.rightMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          textFormat: Text.PlainText
          text: root.kaptuInstalled ? strings.t("hint.leftClick") : strings.t("status.missing")
          color: root.kaptuInstalled
            ? Qt.rgba(
                Commons.Color.popups.text.r,
                Commons.Color.popups.text.g,
                Commons.Color.popups.text.b,
                0.55
              )
            : Commons.Color.urgent
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
        }
      }

      PanelSeparator {
        foreground: Commons.Color.popups.text
      }

      Column {
        id: installedMenu
        visible: root.kaptuInstalled
        width: parent.width
        spacing: Style.space(4)

        PopupMenuRow {
          id: rowStop
          visible: root.recordingActive
          text: "󰓛  " + strings.t("action.stopRecording").arg(root.formatElapsed(root.recordingElapsedMs))
          onTriggered: root.runKaptu("stop")
        }

        PanelSeparator {
          visible: root.recordingActive
          foreground: Commons.Color.popups.text
        }

        PopupMenuRow {
          id: rowCapture
          text: "󰆞  " + strings.t("action.capture")
          onTriggered: root.runKaptu("capture")
        }

        PopupMenuRow {
          id: rowScroll
          text: "󰁅  " + strings.t("action.scroll")
          onTriggered: root.runKaptu("scroll")
        }

        PopupMenuRow {
          id: rowRecord
          text: "󰕧  " + strings.t("action.record")
          onTriggered: root.runKaptu("record")
        }

        PopupMenuRow {
          id: rowOcr
          text: "󰊄  " + strings.t("action.ocr")
          onTriggered: root.runKaptu("ocr")
        }

        PanelSeparator {
          foreground: Commons.Color.popups.text
        }

        PopupMenuRow {
          id: rowHistory
          text: "󰋩  " + strings.t("action.history")
          onTriggered: root.runKaptu("history")
        }

        PopupMenuRow {
          id: rowPin
          text: "󰐃  " + strings.t("action.pin")
          onTriggered: root.runKaptu("pin")
        }

        PanelSeparator {
          foreground: Commons.Color.popups.text
        }

        PopupMenuRow {
          id: rowSettings
          text: "󰒓  " + strings.t("action.settings")
          onTriggered: root.runKaptu("settings")
        }
      }

      Column {
        id: missingGuide
        visible: !root.kaptuInstalled
        width: parent.width
        spacing: Style.space(8)

        Item {
          width: parent.width
          height: missingBody.implicitHeight + Style.space(4)

          Text {
            id: missingBody
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: Style.spacing.controlPaddingX
            anchors.rightMargin: Style.spacing.controlPaddingX
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            wrapMode: Text.WordWrap
            text: strings.t("missing.body").arg(root.releaseTag)
            color: Qt.rgba(
              Commons.Color.popups.text.r,
              Commons.Color.popups.text.g,
              Commons.Color.popups.text.b,
              0.82
            )
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
          }
        }

        Rectangle {
          x: Style.spacing.controlPaddingX
          width: parent.width - Style.spacing.controlPaddingX * 2
          height: urlText.implicitHeight + Style.space(12)
          radius: Style.cornerRadius
          color: Qt.rgba(
            Commons.Color.popups.text.r,
            Commons.Color.popups.text.g,
            Commons.Color.popups.text.b,
            0.08
          )
          border.width: 1
          border.color: Qt.rgba(
            Commons.Color.popups.text.r,
            Commons.Color.popups.text.g,
            Commons.Color.popups.text.b,
            0.14
          )

          Text {
            id: urlText
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: Style.space(8)
            anchors.rightMargin: Style.space(8)
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            wrapMode: Text.WrapAnywhere
            text: root.releaseUrl
            color: Qt.rgba(
              Commons.Color.popups.text.r,
              Commons.Color.popups.text.g,
              Commons.Color.popups.text.b,
              0.9
            )
            font.family: Style.font.family
            font.pixelSize: Math.max(10, Style.font.caption - 1)
          }
        }

        Button {
          x: Style.spacing.controlPaddingX
          width: parent.width - Style.spacing.controlPaddingX * 2
          bordered: true
          selected: true
          foreground: Commons.Color.popups.text
          accent: Commons.Color.accent
          iconText: "󰏌"
          text: strings.t("missing.openRelease").arg(root.releaseTag)
          onClicked: root.openReleasePage()
        }

        PanelSeparator {
          foreground: Commons.Color.popups.text
        }

        PopupMenuRow {
          text: (root.copiedUrl ? "󰄬  " : "󰆏  ") + (root.copiedUrl ? strings.t("missing.copiedUrl") : strings.t("missing.copyUrl"))
          onTriggered: root.copyReleaseUrl()
        }

        PopupMenuRow {
          text: "󰑐  " + strings.t("missing.recheck")
          onTriggered: root.checkInstalled()
        }
      }
    }
  }
}
