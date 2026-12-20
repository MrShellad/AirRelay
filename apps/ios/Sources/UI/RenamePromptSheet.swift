import SwiftUI

/// Compact native bottom sheet for renaming local or remote devices with automatic keyboard focus.
/// Avoids SwiftUI `.alert` + `TextField` presentation glitches inside nested `ScrollView`/`TabView`.
struct RenamePromptSheet: View {
    let title: String
    let placeholder: String
    let hint: String
    @State private var draft: String
    let onSave: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @FocusState private var isFieldFocused: Bool

    init(
        title: String,
        placeholder: String,
        hint: String,
        initialValue: String,
        onSave: @escaping (String) -> Void
    ) {
        self.title = title
        self.placeholder = placeholder
        self.hint = hint
        self._draft = State(initialValue: initialValue)
        self.onSave = onSave
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 14) {
                HIGCard(padding: 0) {
                    HStack(spacing: 8) {
                        TextField(LocalizedStringKey(placeholder), text: $draft)
                            .autocorrectionDisabled(true)
                            .textInputAutocapitalization(.never)
                            .submitLabel(.done)
                            .focused($isFieldFocused)
                            .onSubmit {
                                commitAndDismiss()
                            }

                        if !draft.isEmpty {
                            Button {
                                draft = ""
                            } label: {
                                Image(systemName: "xmark.circle.fill")
                                    .foregroundStyle(.tertiary)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 46)
                }

                Text(LocalizedStringKey(hint))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 4)

                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16)
            .padding(.top, 12)
            .background(Color(.systemGroupedBackground).ignoresSafeArea())
            .navigationTitle(LocalizedStringKey(title))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("取消") {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("保存") {
                        commitAndDismiss()
                    }
                    .fontWeight(.semibold)
                }
            }
            .onAppear {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
                    isFieldFocused = true
                }
            }
        }
        .presentationDetents([.height(220), .large])
        .presentationDragIndicator(.visible)
    }

    private func commitAndDismiss() {
        onSave(draft)
        dismiss()
    }
}
