defmodule Booking.Repo.Migrations.Booking do
  use Ecto.Migration

  def change do
    create table(:people, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :device, :binary, null: false
    end

    create unique_index(:people, [:device])

    # The version of a row is one more each time the row changes: a window shows no row older than the one it has.
    create table(:slots, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :label, :"text collate \"C\"", null: false
      add :seats_left, :integer, null: false
      add :version, :integer, null: false, default: 0
    end

    create constraint(:slots, :seats_left_is_not_negative, check: "seats_left >= 0")
    create index(:slots, [:label, :id])

    create table(:bookings, primary_key: false) do
      add :id, references(:people, type: :binary_id), primary_key: true
      add :slot, :binary_id, null: false
      add :party, :integer, null: false
      add :state, :text, null: false
      add :name, :text
      add :phone, :text
      add :version, :integer, null: false, default: 0
    end

    create table(:amounts, primary_key: false) do
      add :name, :text, primary_key: true
      add :cents, :bigint, null: false
      add :version, :integer, null: false, default: 0
    end

    execute "insert into amounts values ('deposit', 1000), ('quoted', 1000)", "delete from amounts"
  end
end
