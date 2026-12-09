package main

import (
	"fmt"
	"github.com/google/uuid"
	"golang.org/x/text/language"
	"golang.org/x/text/message"
)

type User struct {
	ID    string
	Name  string
	Email string
}

func NewUser(name, email string) *User {
	return &User{
		ID:    uuid.New().String(),
		Name:  name,
		Email: email,
	}
}

func (u *User) String() string {
	p := message.NewPrinter(language.English)
	return p.Sprintf("%s (%s)", u.Name, u.Email)
}

func ValidateUser(u *User) bool {
	return u != nil && u.Name != "" && u.Email != ""
}

func CreateUser(name, email string) *User {
	return NewUser(name, email)
}

func main() {
	user := CreateUser("John Doe", "john@example.com")
	fmt.Println(user.String())
	
	if ValidateUser(user) {
		fmt.Println("User is valid")
	}
}